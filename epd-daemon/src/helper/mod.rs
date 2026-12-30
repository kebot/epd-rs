// SPDX-License-Identifier: AGPL-3.0-only
//! The helper: what E-Ink Settings asks for that needs the system's rights (its Quick Panel's switches, launches, the power menu), and
//! the `state` file that tells it, and the display, what is in front. Nothing of the picture.
//!
//! The decisions are all here, and none of them opens a file or runs a command: what is to be done comes out as `Do`, and `shell`, on
//! the tablet, does it. So every rule is tested on any computer, and the shell stays thin.
pub mod android;
pub mod ask;
pub mod stock;
#[cfg(any(target_os = "linux", target_os = "android"))]
pub mod shell;

use android::Front;
use crate::window::{self, SETTINGS};
use ask::{package, Ask, Power, Switch};
use stock::{Conf, ForNow, Mode, Preinstalled};

/// E-Ink Settings' service speaks every 45 s: after this long without a word it is gone, and the helper looks for itself.
const SILENT_S: f64 = 120.0;
/// A command: the program and its words, with no shell between them.
pub type Cmd = Vec<String>;
fn cmd(words: &[&str]) -> Cmd { words.iter().map(|w| w.to_string()).collect() }

#[derive(Clone, Debug, PartialEq)]
pub enum Do {
    /// Run these one after the other, after every command asked for before them.
    Run(Vec<Cmd>),
    /// SystemUI's status row into the `statusbar` file, for the Quick Panel.
    StatusBar,
    /// Home, then every task of the recents removed.
    CloseAll,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Touch { Nothing, /** Set the kernel's sleep state to on: it wakes the touch chip. */ Wake, /** Read the driver's word for it. */ Look }

pub struct Helper {
    conf: Conf,
    list: Option<Preinstalled>,
    app: String,
    page: String,
    /// The last app in front that was not one of E-Ink Settings' pages: the Quick Panel shows its light.
    under: String,
    locked: bool,
    night: bool,
    screen_on: Option<bool>,
    for_now: Option<ForNow>,
    mode: Mode,
    started: f64,
    /// When E-Ink Settings' service last spoke, once it has said it is there; when a window last came by an event.
    heard_at: Option<f64>,
    window_at: f64,
    touch_on: bool,
    touch_look_at: f64,
    fixes: u32,
    fixed_at: f64,
    services_next: f64,
    /// The front light's two channels for the state file; -1 where there is none (the Go 10.3).
    pub light: (i32, i32),
}

impl Helper {
    pub fn new(t: f64) -> Helper {
        Helper { conf: Conf::default(), list: None, app: String::new(), page: String::new(), under: String::new(), locked: false, night: false, screen_on: None,
            for_now: None, mode: Mode::Hd, started: t, heard_at: None, window_at: f64::MIN, touch_on: false, touch_look_at: 0.0, fixes: 0, fixed_at: f64::MIN,
            services_next: t, light: (-1, -1) }
    }

    /// The events file was found. What is in it already happened; what is still true is asked for instead.
    pub fn opened(&self) -> Vec<Do> {
        vec![Do::Run(vec![cmd(&["/system/bin/am", "broadcast", "-n", "com.bookedos.epdsettings/.CmdReceiver", "-a", "com.bookedos.epdsettings.CMD", "--es", "cmd", "state_sync", "--es", "pkg", ""])])]
    }

    pub fn event(&mut self, line: &str, t: f64) -> Vec<Do> {
        let a = ask::ask(line);
        // only the service's own words bring a silent feed back: a page of E-Ink Settings writes here too, while the service may be off
        if a == Ask::Alive || self.alive(t) { self.heard_at = Some(t); }
        let todo = match a {
            Ask::Alive | Ask::Nothing => vec![],
            Ask::Window { app, page, locked } => {
                if let Some(page) = page { if !app.is_empty() && self.front(&app, &page) { self.window_at = t; } }
                if let Some(l) = locked { self.locked = l; self.window_at = t; }
                vec![]
            }
            Ask::Night(n) => { self.night = n; vec![] }
            Ask::ForNow { app, mode } => {
                if !self.conf.experimental {
                    let saved = stock::saved(&self.conf, self.list.as_ref(), &app);
                    self.for_now = (mode != saved).then_some(ForNow { app, mode, saved });
                }
                vec![]
            }
            Ask::StatusIcons => vec![Do::StatusBar],
            Ask::OpenPanel { started } => {
                let up = window::is_panel(&self.app, &self.page);
                let mut open = cmd(&["/system/bin/am", "start", "-n", "com.bookedos.epdsettings/.QuickPanelActivity"]);
                if self.app != SETTINGS && package(&self.app) { open.extend(["--es".into(), "pkg".into(), self.app.clone()]); }   // the app it opens over
                if up || started { vec![Do::StatusBar] } else { vec![Do::StatusBar, Do::Run(vec![cmd(&["/system/bin/cmd", "statusbar", "collapse"]), open])] }
            }
            Ask::Set(what, n) => {
                let on = n != 0;
                let pick = |yes: &'static str, no: &'static str| if on { yes } else { no };
                let c = match what {
                    Switch::Wifi => cmd(&["/system/bin/svc", "wifi", pick("enable", "disable")]),
                    Switch::Bluetooth => cmd(&["/system/bin/svc", "bluetooth", pick("enable", "disable")]),
                    Switch::Airplane => cmd(&["/system/bin/cmd", "connectivity", "airplane-mode", pick("enable", "disable")]),
                    Switch::Dark => cmd(&["/system/bin/cmd", "uimode", "night", pick("yes", "no")]),
                    Switch::DoNotDisturb => cmd(&["/system/bin/cmd", "notification", "set_dnd", pick("priority", "off")]),
                    Switch::Saver => cmd(&["/system/bin/cmd", "power", "set-mode", pick("1", "0")]),
                    Switch::Location => cmd(&["/system/bin/cmd", "location", "set-location-enabled", pick("true", "false")]),
                    // the plain lock only: fixed-to-user-rotation and the sensor restriction outlive this program, and nothing undoes them here
                    Switch::Rotation => cmd(&["/system/bin/cmd", "window", "user-rotation", pick("free", "lock")]),
                    Switch::Rotate => cmd(&["/system/bin/cmd", "window", "user-rotation", "lock", &(n & 3).to_string()]),
                    // the C engine's learnt state; this engine learns nothing between runs
                    Switch::EngineReset => return vec![],
                };
                vec![Do::Run(vec![c])]
            }
            Ask::Launch { component, action } => vec![Do::Run(vec![cmd(&["/system/bin/am", "start", "--user", "0", "-f", "0x10008000", "-n", &component, "-a", &action])])],
            Ask::CloseAll => vec![Do::CloseAll],
            Ask::TimeZone(z) => vec![Do::Run(vec![cmd(&["/system/bin/cmd", "time_zone_detector", "suggest_manual_time_zone", "--zone_id", &z])])],
            Ask::Power(p) => vec![Do::Run(vec![match p {
                Power::OpenShade => cmd(&["/system/bin/cmd", "statusbar", "expand-notifications"]),
                Power::Sleep => cmd(&["/system/bin/input", "keyevent", "KEYCODE_SLEEP"]),
                Power::Reboot => cmd(&["/system/bin/svc", "power", "reboot"]),
                Power::Off => cmd(&["/system/bin/svc", "power", "shutdown"]),
            }])],
        };
        self.settle();
        todo
    }

    /// A window in front. The shade and the keyboard come over an app without taking its place. False when it changes nothing.
    fn front(&mut self, app: &str, page: &str) -> bool {
        if window::covers(app, page) { return false; }
        if app != SETTINGS { self.under = app.into(); }
        (self.app, self.page) = (app.into(), page.into());
        true
    }

    /// `debug.tracing.screen_state`. A screen that goes off locks.
    pub fn screen(&mut self, on: bool) {
        if self.screen_on == Some(on) { return; }
        self.screen_on = Some(on);
        if !on { self.locked = true; }
        self.settle();
    }

    /// The touch chip can stay asleep after a night off the charger: woken at every display on, then looked at 0.7 s later and every 3 s.
    pub fn touch(&mut self, t: f64) -> Touch {
        if self.screen_on != Some(true) { self.touch_on = false; return Touch::Nothing; }
        if !self.conf.touch_wake { return Touch::Nothing; }
        if !self.touch_on { (self.touch_on, self.touch_look_at) = (true, t + 0.7); return Touch::Wake; }
        if t < self.touch_look_at { return Touch::Nothing; }
        self.touch_look_at = t + 3.0;
        Touch::Look
    }

    fn alive(&self, t: f64) -> bool { self.heard_at.is_some_and(|h| t - h < SILENT_S) }
    /// The window dump is the only way to the front when the feed is silent, and to the lock screen's end while it is up.
    pub fn wants_window_dump(&self, t: f64) -> bool { !self.alive(t) || (self.locked && self.screen_on == Some(true)) }
    /// `dumpsys window`, begun at `started`. One begun before the last window event is older than what that event said.
    pub fn window_dump(&mut self, f: &Front, started: f64) {
        // a dump that says nothing of the front (cut short, the window manager busy) changes nothing
        if started < self.window_at || (f.locked.is_none() && f.app.is_none()) { return; }
        self.locked = f.locked.unwrap_or(false);
        if let (false, Some((app, page))) = (self.locked, &f.app) { if package(app) { self.front(app, page); } }
        self.settle();
    }

    /// A silent feed may be our accessibility service turned off (an update of the app does it): the list is looked at then.
    /// True at most every 5 s (10 s after the first 150 s): the answer comes back to `services`.
    pub fn wants_services(&mut self, t: f64) -> bool {
        let due = !self.alive(t) && t >= self.services_next;
        if due { self.services_next = t + if t - self.started < 150.0 { 5.0 } else { 10.0 }; }
        due
    }
    /// The list of the accessibility services that are on. `stopped`: the owner has left ours off on purpose (helper.stop).
    pub fn services(&mut self, t: f64, answer: &str, stopped: bool) -> Vec<Do> {
        if stopped || t - self.fixed_at <= if self.fixes >= 5 { 3600.0 } else { 20.0 } { return vec![]; }
        let Some(list) = android::services_with_ours(answer) else { return vec![] };
        (self.fixes, self.fixed_at) = (self.fixes + 1, t);
        vec![Do::Run(vec![cmd(&["/system/bin/cmd", "settings", "put", "secure", "enabled_accessibility_services", &list]),
                          cmd(&["/system/bin/cmd", "settings", "put", "secure", "accessibility_enabled", "1"])])]
    }

    pub fn screen_off(&self) -> bool { self.screen_on == Some(false) }
    pub fn night(&mut self, on: bool) { self.night = on; }
    pub fn conf(&mut self, c: Conf) { self.conf = c; self.settle(); }
    pub fn list(&mut self, l: Option<Preinstalled>) { self.list = l; self.settle(); }

    /// The mode in force for the app in front: its saved one, or one picked for now while that holds.
    fn settle(&mut self) {
        let mut m = stock::saved(&self.conf, self.list.as_ref(), &self.app);
        if let Some(f) = &self.for_now {
            if self.conf.experimental || !f.holds(&self.app, m) { self.for_now = None; } else if f.app == self.app { m = f.mode; }
        }
        self.mode = m;
    }

    /// The `state` file, for E-Ink Settings and the display. The names and their order are the C engine's.
    pub fn state(&self) -> String {
        let scope = if self.app != SETTINGS { &self.app } else if !self.conf.light_edit.is_empty() && self.page.contains("MainActivity") { &self.conf.light_edit } else { &self.under };
        let light_own = if !scope.is_empty() && self.conf.lights.contains(scope) { scope.as_str() } else { "" };
        let temp = self.for_now.as_ref().map_or(String::new(), |f| format!("{}:{}", f.app, f.mode.name()));
        format!("fg={}\nclass={}\ntouch_lock=0\ncold={}\nwarm={}\nadjust={}\nuinput=0\nlight_own={light_own}\nprofile={}\nprofile_forced={}\nstock_mode={}\nstock_temp={temp}\nnight={}\nlocked={}\n",
            self.app, self.page, self.light.0, self.light.1, self.page.contains("QuickAdjustActivity") as u8,
            if self.conf.experimental { "experimental" } else { "stock" }, self.conf.forced as u8, self.mode.name(), self.night as u8, self.locked as u8)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn runs(d: &[Do]) -> Vec<String> { d.iter().flat_map(|d| match d { Do::Run(c) => c.iter().map(|c| c.join(" ")).collect(), d => vec![format!("{d:?}")] }).collect() }
    fn key<'a>(s: &'a str, k: &str) -> &'a str { s.lines().find_map(|l| l.strip_prefix(k)?.strip_prefix('=')).unwrap() }
    fn helper() -> Helper {
        let mut h = Helper::new(0.0);
        h.conf(Conf::read("stock_app=org.read:regal\nlight_app=org.read:3:4\n", ""));
        h.list(Some(Preinstalled::read("com.android.settings\n")));
        h
    }

    #[test]
    fn the_state_follows_the_windows() {
        let mut h = helper();
        assert_eq!(h.state(), "fg=\nclass=\ntouch_lock=0\ncold=-1\nwarm=-1\nadjust=0\nuinput=0\nlight_own=\nprofile=stock\nprofile_forced=0\nstock_mode=hd\nstock_temp=\nnight=0\nlocked=0\n");
        h.event("1 WINDOW org.read org.read.Main keyguard=0", 1.0);
        let s = h.state();
        assert_eq!((key(&s, "fg"), key(&s, "class"), key(&s, "stock_mode"), key(&s, "light_own")), ("org.read", "org.read.Main", "regal", "org.read"));
        // the shade, the keyboard and the panel come over it; the panel shows the light of the app under it
        h.event("2 WINDOW com.android.systemui FrameLayout", 2.0);
        h.event("3 WINDOW com.bookedos.keyboard android.inputmethodservice.SoftInputWindow", 3.0);
        assert_eq!(key(&h.state(), "fg"), "org.read");
        h.event("4 WINDOW com.bookedos.epdsettings com.bookedos.epdsettings.QuickPanelActivity", 4.0);
        assert_eq!((key(&h.state(), "fg"), key(&h.state(), "light_own")), ("com.bookedos.epdsettings", "org.read"));
        h.event("5 WINDOW com.android.settings com.android.settings.Main", 5.0);
        assert_eq!((key(&h.state(), "stock_mode"), key(&h.state(), "light_own")), ("hd", ""));
        h.event("6 WINDOW org.other X", 6.0);
        assert_eq!(key(&h.state(), "stock_mode"), "speed");
        h.event("7 NIGHT 1", 7.0);
        h.screen(false);
        assert_eq!((key(&h.state(), "night"), key(&h.state(), "locked")), ("1", "1"));
        h.event("8 WINDOW org.other keyguard=0", 8.0);
        assert_eq!((key(&h.state(), "locked"), key(&h.state(), "class")), ("0", "X"));
    }

    #[test]
    fn a_mode_for_now_lasts_while_its_app_does() {
        let mut h = helper();
        h.event("1 WINDOW org.other X", 1.0);
        h.event("2 STOCK_TEMP org.other hd", 2.0);
        assert_eq!((key(&h.state(), "stock_mode"), key(&h.state(), "stock_temp")), ("hd", "org.other:hd"));
        h.event("3 WINDOW com.bookedos.epdsettings com.bookedos.epdsettings.QuickPanelActivity", 3.0);
        assert_eq!(key(&h.state(), "stock_temp"), "org.other:hd");      // waits under the panel
        h.event("4 WINDOW org.other X", 4.0);
        assert_eq!(key(&h.state(), "stock_mode"), "hd");
        h.conf(Conf::read("stock_other=fast", ""));                     // a saved mode that changes: the newer choice wins
        assert_eq!((key(&h.state(), "stock_mode"), key(&h.state(), "stock_temp")), ("fast", ""));
        h.event("5 STOCK_TEMP org.other fast", 5.0);
        assert_eq!(key(&h.state(), "stock_temp"), "");                  // its saved mode: nothing to hold
        h.event("6 STOCK_TEMP org.other speed", 6.0);
        h.event("7 WINDOW org.third Y", 7.0);
        assert_eq!(key(&h.state(), "stock_temp"), "");                  // another app ends it
        h.conf(Conf::read("", "refresh_profile=experimental"));
        h.event("8 STOCK_TEMP org.third speed", 8.0);
        assert_eq!((key(&h.state(), "stock_temp"), key(&h.state(), "profile"), key(&h.state(), "profile_forced")), ("", "experimental", "1"));
    }

    #[test]
    fn what_the_quick_panel_asks_for() {
        let mut h = helper();
        assert_eq!(runs(&h.event("1 SET wifi 1", 1.0)), ["/system/bin/svc wifi enable"]);
        assert_eq!(runs(&h.event("1 SET dnd 0", 1.0)), ["/system/bin/cmd notification set_dnd off"]);
        assert_eq!(runs(&h.event("1 SET rotate 5", 1.0)), ["/system/bin/cmd window user-rotation lock 1"]);
        assert_eq!(runs(&h.event("1 SET engine_reset 0", 1.0)), Vec::<String>::new());
        assert_eq!(runs(&h.event("1 REBOOT", 1.0)), ["/system/bin/svc power reboot"]);
        assert_eq!(runs(&h.event("1 TZ_SET Europe/Paris", 1.0)), ["/system/bin/cmd time_zone_detector suggest_manual_time_zone --zone_id Europe/Paris"]);
        assert_eq!(runs(&h.event("1 CLOSE_ALL", 1.0)), ["CloseAll"]);
        h.event("2 WINDOW org.read org.read.Main", 2.0);
        assert_eq!(runs(&h.event("3 OPEN_PANEL", 3.0)), ["StatusBar", "/system/bin/cmd statusbar collapse", "/system/bin/am start -n com.bookedos.epdsettings/.QuickPanelActivity --es pkg org.read"]);
        assert_eq!(runs(&h.event("3 OPEN_PANEL started", 3.0)), ["StatusBar"]);
        h.event("4 WINDOW com.bookedos.epdsettings com.bookedos.epdsettings.QuickPanelActivity", 4.0);
        assert_eq!(runs(&h.event("5 OPEN_PANEL", 5.0)), ["StatusBar"]);   // already up
        assert_eq!(runs(&h.event("6 SCREEN_ON", 6.0)), Vec::<String>::new());
    }

    #[test]
    fn a_silent_feed_is_looked_after() {
        let mut h = helper();
        assert!(h.wants_window_dump(0.0) && h.wants_services(0.0) && !h.wants_services(4.0) && h.wants_services(5.0));
        h.event("1 SERVICE_UP", 1.0);
        assert!(!h.wants_window_dump(2.0) && !h.wants_services(2.0));
        h.screen(true); h.screen(false); h.screen(true);
        assert!(h.wants_window_dump(2.0));                               // locked, and on
        h.window_dump(&Front::default(), 2.5);                           // said nothing
        assert!(h.wants_window_dump(2.5));
        h.window_dump(&Front { locked: Some(false), app: Some(("org.read".into(), "M".into())) }, 3.0);
        assert!(!h.wants_window_dump(3.0) && key(&h.state(), "fg") == "org.read");
        h.event("4 WINDOW org.other X", 4.0);
        h.window_dump(&Front { locked: Some(false), app: Some(("org.read".into(), "M".into())) }, 3.5);   // begun before that event
        assert_eq!(key(&h.state(), "fg"), "org.other");
        h.event("150 OPEN_PANEL", 150.0);                                // E-Ink Settings' page is not its service
        assert!(h.wants_window_dump(200.0) && h.wants_services(200.0) && !h.wants_services(201.0));
        h.window_dump(&Front { locked: Some(false), app: Some(("Splash Screen".into(), String::new())) }, 200.0);
        assert_eq!(key(&h.state(), "fg"), "org.other");                 // not an app's name
        let fix = h.services(200.0, "null\n", false);
        assert_eq!(runs(&fix).len(), 2);
        assert!(h.services(215.0, "null\n", false).is_empty());        // not again so soon
        assert!(h.services(300.0, "null\n", true).is_empty());         // the owner left it off
        assert!(h.services(300.0, "", false).is_empty());
    }

    #[test]
    fn the_touch_chip_after_a_wake() {
        let mut h = helper();
        assert_eq!(h.touch(0.0), Touch::Nothing);
        h.screen(true);
        assert_eq!([h.touch(1.0), h.touch(1.5), h.touch(1.8), h.touch(3.0), h.touch(4.8)], [Touch::Wake, Touch::Nothing, Touch::Look, Touch::Nothing, Touch::Look]);
        h.screen(false);
        assert_eq!(h.touch(5.0), Touch::Nothing);
        h.screen(true);
        assert_eq!(h.touch(6.0), Touch::Wake);
        h.conf(Conf::read("tp_wake=0", ""));
        h.screen(false); h.screen(true);
        assert_eq!(h.touch(7.0), Touch::Nothing);
    }
}

// SPDX-License-Identifier: AGPL-3.0-only
//! What is in front of the user, put together from the events and the helper's `state` file.
use crate::{feed::Event, helper::stock::Mode, window::{self, SETTINGS}};
use epd_engine::{engine::{Front, Pad}, refresh::Style};

/// These show their strokes and pages themselves, through the request ring.
const THEMSELVES: [&str; 2] = ["com.bookedos.inknotes", "com.bookedos.reader"];
/// A key was tapped no longer ago than this: typing.
const TYPING_S: f64 = 2.0;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Desk { pub app: String, page: String, /** The app and page the `state` file named last. */ told: (String, String), pub locked: bool, night: bool, speed: bool, /** When a key of the keyboard was last tapped. */ pub key_at: Option<f64>, pub pad: Option<Pad> }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum News { /** The Quick Panel is up: show it fast. */ Panel, /** It has gone: clean what it leaves behind. */ PanelGone }

impl Desk {
    /// Lines `name=value` of the helper. The app it names counts when that changes: the events are quicker, but when they are
    /// silent the helper follows the front by itself.
    pub fn state(&mut self, text: &str) {
        let mut told = (String::new(), String::new());
        for (name, value) in text.lines().filter_map(|l| l.split_once('=')) {
            match name {
                "fg" => told.0 = value.into(),
                "class" => told.1 = value.into(),
                "stock_mode" => self.speed = Mode::from_name(value) == Some(Mode::Speed),   // every other mode draws in all greys
                "night" => self.night = value == "1",
                "locked" => self.locked = value == "1",
                _ => {}
            }
        }
        if told != self.told {
            self.told = told.clone();
            if !told.0.is_empty() && told.0 != self.app { (self.key_at, self.pad) = (None, None); }
            if !told.0.is_empty() { (self.app, self.page) = told; }
        }
    }
    pub fn event(&mut self, e: Event) -> Option<News> {
        match e {
            Event::Night(on) => { self.night = on; None }
            Event::Window { app, page, locked } => {
                if let Some(l) = locked { self.locked = l; }
                let page = page.filter(|_| !app.is_empty())?;   // None: only the lock
                if window::covers(&app, &page) { return None; }
                let was = self.panel();
                if app != self.app { self.key_at = None; self.pad = None; }
                (self.app, self.page) = (app, page);
                match (was, self.panel()) { (_, true) => Some(News::Panel), (true, false) => Some(News::PanelGone), _ => None }
            }
        }
    }
    fn panel(&self) -> bool { window::is_panel(&self.app, &self.page) }
    /// Android draws these into the buffer that is on the screen already: nothing tells of it but the content.
    pub fn silent(&self) -> bool { self.locked || self.app == SETTINGS }
    pub fn front(&self, t: f64) -> Front {
        Front { app: self.app.clone(), pad: self.pad, locked: self.locked,
            follow_pen: !self.app.is_empty() && !self.locked && !self.night && self.app != SETTINGS && !THEMSELVES.contains(&self.app.as_str()) && !self.app.contains("launcher"),
            style: if self.speed { Style::Speed } else { Style::Quality }, typing: self.key_at.is_some_and(|k| t - k < TYPING_S) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn window(d: &mut Desk, app: &str, page: &str) -> Option<News> { d.event(Event::Window { app: app.into(), page: Some(page.into()), locked: Some(false) }) }
    #[test]
    fn the_quick_panel_comes_and_goes() {
        let mut d = Desk::default();
        d.state("fg=com.android.launcher3\nclass=x\nstock_mode=hd\n");
        assert!(!d.front(0.0).follow_pen);
        assert_eq!(window(&mut d, "org.draw", "org.draw.Main"), None);
        assert!(d.front(0.0).follow_pen);
        assert_eq!(window(&mut d, SETTINGS, "com.bookedos.epdsettings.QuickPanelActivity"), Some(News::Panel));
        assert!(d.silent() && !d.front(0.0).follow_pen);
        assert_eq!(window(&mut d, "com.android.systemui", "FrameLayout"), None);
        assert_eq!(window(&mut d, "org.draw", "org.draw.Main"), Some(News::PanelGone));
    }
    #[test]
    fn a_keyboard_is_not_the_app_in_front_but_its_settings_are() {
        let mut d = Desk::default();
        window(&mut d, "org.draw", "org.draw.Main");
        d.key_at = Some(1.0);
        window(&mut d, "com.bookedos.keyboard", "android.inputmethodservice.SoftInputWindow");
        assert!(d.app == "org.draw" && d.front(2.9).typing && !d.front(3.1).typing);
        window(&mut d, "com.bookedos.keyboard", "com.bookedos.keyboard.SettingsActivity");
        assert!(d.app == "com.bookedos.keyboard" && !d.front(1.5).typing);
    }
    #[test]
    fn who_does_it_itself() {
        let mut d = Desk::default();
        for app in THEMSELVES { window(&mut d, app, "P"); assert!(!d.front(0.0).follow_pen); }
        window(&mut d, "org.draw", "P"); d.event(Event::Night(true));
        assert!(!d.front(0.0).follow_pen);
        d.state("night=0\nstock_mode=speed\nlocked=1");
        assert!(d.front(0.0).style == Style::Speed && d.front(0.0).locked && d.app == "org.draw");
    }
    #[test]
    fn the_helper_names_the_front_when_the_events_are_silent() {
        let (mut d, mut h) = (Desk::default(), crate::helper::Helper::new(0.0));
        h.event("1 WINDOW org.draw org.draw.Main", 1.0);
        d.state(&h.state());
        assert_eq!(d.app, "org.draw");
        d.event(crate::feed::event("2 WINDOW org.read org.read.Main").unwrap());
        d.state(&h.state());   // written before the helper heard of it: not news
        assert_eq!(d.app, "org.read");
        d.state("fg=org.other\nclass=org.other.Main\n");   // the helper saw it in the window dump
        assert_eq!(d.app, "org.other");
        h.event("3 NIGHT 1", 3.0); h.event("3 WINDOW keyguard=1", 3.0);
        h.conf(crate::helper::stock::Conf::read("stock_other=speed\n", ""));
        h.list(Some(crate::helper::stock::Preinstalled::read("")));
        d.state(&h.state());
        assert!(d.locked && d.front(3.0).style == Style::Speed && !d.front(3.0).follow_pen, "night, the lock and the mode as the helper wrote them");
    }
    #[test]
    fn a_line_with_only_the_lock() {
        let mut d = Desk::default();
        window(&mut d, "org.draw", "org.draw.Main");
        for line in ["1 WINDOW keyguard=1", "1 WINDOW org.other keyguard=1"] {
            d.event(crate::feed::event(line).unwrap());
            assert!(d.locked && d.app == "org.draw", "{line}");
        }
        d.event(crate::feed::event("2 WINDOW keyguard=0").unwrap());
        assert!(!d.locked);
    }
}

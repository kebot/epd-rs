// SPDX-License-Identifier: AGPL-3.0-only
//! The refresh mode of the app in front, as E-Ink Settings lets the owner choose it, and the keys of epd.conf the helper reads.
use crate::window;
use std::collections::HashSet;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode { Hd, Regal, Speed, Fast, Auto }
impl Mode {
    const ALL: [(Mode, &'static str); 5] = [(Mode::Hd, "hd"), (Mode::Regal, "regal"), (Mode::Speed, "speed"), (Mode::Fast, "fast"), (Mode::Auto, "auto")];
    pub fn name(self) -> &'static str { Self::ALL.iter().find(|(m, _)| *m == self).map(|(_, n)| *n).expect("every mode has a name") }
    pub fn from_name(n: &str) -> Option<Mode> { Self::ALL.iter().find(|(_, name)| *name == n).map(|(m, _)| *m) }
}

/// What epd.conf and the owner's epd.override say, as far as the helper is concerned. Every other key is the engine's.
#[derive(Clone, Debug, PartialEq)]
pub struct Conf {
    pub experimental: bool,
    /// The profile was set in epd.override: Settings shows it, and cannot change it.
    pub forced: bool,
    pub system: Mode,
    pub other: Mode,
    /// `stock_app=<package>:<mode>`; a later line for the same app wins.
    pub rules: Vec<(String, Mode)>,
    /// The apps with a front light of their own (`light_app=<package>:<cold>:<warm>`).
    pub lights: Vec<String>,
    /// The scope E-Ink Settings' main page edits (`light_edit`).
    pub light_edit: String,
    /// The touch chip is woken at every display on (`tp_wake`).
    pub touch_wake: bool,
}
impl Default for Conf {
    fn default() -> Conf { Conf { experimental: false, forced: false, system: Mode::Hd, other: Mode::Speed, rules: vec![], lights: vec![], light_edit: String::new(), touch_wake: true } }
}

/// C's atoi: the number at the start, 0 when there is none.
fn leading_int(v: &str) -> i64 {
    let v = v.trim_start();
    let end = v.char_indices().take_while(|(i, c)| c.is_ascii_digit() || (*i == 0 && (*c == '-' || *c == '+'))).last().map_or(0, |(i, c)| i + c.len_utf8());
    v[..end].parse().unwrap_or(0)
}

impl Conf {
    /// `conf` is E-Ink Settings' epd.conf, `over` the owner's epd.override, read after it.
    pub fn read(conf: &str, over: &str) -> Conf {
        let mut c = Conf::default();
        for (text, overriding) in [(conf, false), (over, true)] {
            for (k, v) in crate::conf::pairs(text) {
                // the stock keys as E-Ink Settings reads them: blanks and a CR around the value do not count
                let vs = v.trim_matches(|c| c == ' ' || c == '\t' || c == '\r');
                match k {
                    "refresh_profile" => { c.experimental = vs == "experimental"; c.forced |= overriding; }
                    "stock_system" => if let Some(m) = Mode::from_name(vs) { c.system = m },
                    "stock_other" => if let Some(m) = Mode::from_name(vs) { c.other = m },
                    "stock_app" => if let Some((app, m)) = vs.rsplit_once(':').and_then(|(a, m)| Some((a, Mode::from_name(m)?))) {
                        if app.is_empty() || app.len() >= 128 { continue; }
                        match c.rules.iter_mut().find(|(a, _)| a == app) { Some(r) => r.1 = m, None => c.rules.push((app.into(), m)) }
                    },
                    "light_edit" => c.light_edit = v.chars().take(95).collect(),
                    "light_app" if c.lights.len() < 48 => {
                        // <package>:<cold>:<warm>: the package is what comes before the last two colons
                        let Some((head, _warm)) = v.rsplit_once(':') else { continue };
                        let Some((app, _cold)) = head.rsplit_once(':') else { continue };
                        if !app.is_empty() { c.lights.push(app.chars().take(95).collect()); }
                    }
                    "tp_wake" => c.touch_wake = leading_int(v) != 0,
                    _ => {}
                }
            }
        }
        c
    }
}

/// The packages that came with the system, one a line, written by E-Ink Settings (stock_system.list).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Preinstalled(HashSet<String>);
impl Preinstalled {
    pub fn read(text: &str) -> Preinstalled { Preinstalled(text.lines().filter(|l| !l.is_empty()).map(Into::into).collect()) }
}

/// The mode an app has when nobody picked one for now. Without the list nobody knows which apps are the system's: HD, the safe one,
/// whatever the app's rule says.
pub fn saved(c: &Conf, list: Option<&Preinstalled>, app: &str) -> Mode {
    let Some(list) = list.filter(|_| !app.is_empty()) else { return Mode::Hd };
    if let Some((_, m)) = c.rules.iter().find(|(a, _)| a == app) { return *m; }
    if list.0.contains(app) { c.system } else { c.other }
}


/// A mode picked in the Quick Panel for one app, and the app's saved mode at that moment.
#[derive(Clone, Debug, PartialEq)]
pub struct ForNow { pub app: String, pub mode: Mode, pub saved: Mode }
impl ForNow {
    /// Still in force? In its own app until the saved mode changes (the newer choice wins); over a passing window it waits; any other app ends it.
    pub fn holds(&self, app: &str, saved_now: Mode) -> bool { if app == self.app { self.saved == saved_now } else { window::passing(app) } }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reads_the_keys_as_settings_writes_them() {
        let c = Conf::read("# x\nrefresh_profile=stock\nstock_system= regal \r\nstock_other=slow\nstock_app=a.b:fast\nstock_app=a.b:auto\nstock_app=:hd\nlight_app=c.d:3:4\nlight_app=nocolon\ntp_wake=0\n",
                           "refresh_profile=experimental\nstock_app=e.f:speed\n");
        assert!(c.experimental && c.forced && !c.touch_wake);
        assert_eq!((c.system, c.other), (Mode::Regal, Mode::Speed));
        assert_eq!(c.rules, vec![("a.b".to_string(), Mode::Auto), ("e.f".to_string(), Mode::Speed)]);
        assert_eq!(c.lights, ["c.d"]);
        assert!(!Conf::read("refresh_profile=experimental", "").forced);
        assert!(Conf::read("", "").touch_wake && !Conf::read("tp_wake=x", "").touch_wake);
    }
    #[test]
    fn the_mode_of_an_app() {
        let c = Conf::read("stock_app=a.b:fast\nstock_app=sys.x:regal", "");
        let list = Preinstalled::read("sys.x\nsys.y\n");
        assert_eq!(saved(&c, None, "a.b"), Mode::Hd);              // no list: HD, even with a rule
        assert_eq!(saved(&c, Some(&list), ""), Mode::Hd);
        assert_eq!(saved(&c, Some(&list), "a.b"), Mode::Fast);
        assert_eq!(saved(&c, Some(&list), "sys.x"), Mode::Regal);
        assert_eq!(saved(&c, Some(&list), "sys.y"), Mode::Hd);
        assert_eq!(saved(&c, Some(&list), "other"), Mode::Speed);
    }
    #[test]
    fn a_mode_for_now() {
        let f = ForNow { app: "a.b".into(), mode: Mode::Speed, saved: Mode::Hd };
        assert!(f.holds("a.b", Mode::Hd) && !f.holds("a.b", Mode::Regal));
        assert!(f.holds("com.bookedos.epdsettings", Mode::Hd) && f.holds("", Mode::Hd));
        assert!(!f.holds("c.d", Mode::Hd));
        for m in Mode::ALL { assert_eq!(Mode::from_name(m.0.name()), Some(m.0)); }
    }
}

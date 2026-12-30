// SPDX-License-Identifier: AGPL-3.0-only
//! What an event line asks of the helper. Every name that will reach a command is checked here, so nothing unchecked goes further.
use crate::feed::{self, Event};
use super::stock::Mode;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Switch { Wifi, Bluetooth, Airplane, Dark, DoNotDisturb, Saver, Location, EngineReset, Rotation, Rotate }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Power { OpenShade, Sleep, Reboot, Off }

#[derive(Clone, Debug, PartialEq)]
pub enum Ask {
    /// HEARTBEAT, SERVICE_UP: E-Ink Settings' service is there.
    Alive,
    /// A window came to the front. `page` is None when the line named no class, only the lock screen's state.
    Window { app: String, page: Option<String>, locked: Option<bool> },
    Night(bool),
    /// The Quick Panel's Refresh row: this mode for this app, for now.
    ForNow { app: String, mode: Mode },
    StatusIcons,
    /// The edge swipe. `started`: E-Ink Settings has opened the panel itself.
    OpenPanel { started: bool },
    Set(Switch, i32),
    /// An app's quick menu option that only the home app may start.
    Launch { component: String, action: String },
    CloseAll,
    TimeZone(String),
    Power(Power),
    /// Any other word that is meant for someone else (also a line from another time), or a line that does not hold together.
    Nothing,
}

fn name_of(s: &str, extra: &[u8], longest: usize) -> bool {
    !s.is_empty() && s.len() < longest && s.bytes().all(|b| b.is_ascii_alphanumeric() || extra.contains(&b))
}
/// An activity, `package/class`, as `am start -n` takes it.
pub fn component(s: &str) -> bool { s.contains('/') && name_of(s, b"./_$", 200) }
/// An Olson zone: `Europe/Paris`, `America/Argentina/Buenos_Aires`, `UTC`.
pub fn zone(z: &str) -> bool {
    let ok_start = z.starts_with(|c: char| c.is_ascii_uppercase()) || z == "UTC";
    ok_start && name_of(z, b"/_+-", 64) && z.matches('/').count() <= 2 && !z.contains("//") && !z.ends_with('/')
}
/// A package name as an app can have it.
pub fn package(p: &str) -> bool { name_of(p, b"._", 128) }

pub fn ask(line: &str) -> Ask {
    let mut w = line.split_ascii_whitespace().skip(1);
    let Some(word) = w.next() else { return Ask::Nothing };
    let mut next = || w.next();
    match word {
        "HEARTBEAT" | "SERVICE_UP" => Ask::Alive,
        "WINDOW" | "NIGHT" => match feed::event(line) {
            Some(Event::Window { app, page, locked }) => Ask::Window { app, page, locked },
            Some(Event::Night(on)) => Ask::Night(on),
            None => Ask::Nothing,
        },
        "STOCK_TEMP" => match (next(), next().and_then(Mode::from_name)) {
            (Some(app), Some(mode)) if app.len() < 128 => Ask::ForNow { app: app.into(), mode },
            _ => Ask::Nothing,
        },
        "STATUS_ICONS" => Ask::StatusIcons,
        "OPEN_PANEL" => Ask::OpenPanel { started: next() == Some("started") },
        "SET" => {
            let what = match next() {
                Some("wifi") => Switch::Wifi, Some("bt") => Switch::Bluetooth, Some("airplane") => Switch::Airplane, Some("dark") => Switch::Dark,
                Some("dnd") => Switch::DoNotDisturb, Some("saver") => Switch::Saver, Some("location") => Switch::Location,
                Some("engine_reset") => Switch::EngineReset, Some("rotation") => Switch::Rotation, Some("rotate") => Switch::Rotate,
                _ => return Ask::Nothing,
            };
            Ask::Set(what, next().and_then(|n| n.parse().ok()).unwrap_or(0))
        }
        "LAUNCH" => match (next(), next()) {
            (Some(c), Some(a)) if component(c) && name_of(a, b"._", 160) => Ask::Launch { component: c.into(), action: a.into() },
            _ => Ask::Nothing,
        },
        "CLOSE_ALL" => Ask::CloseAll,
        "TZ_SET" => next().filter(|z| zone(z)).map_or(Ask::Nothing, |z| Ask::TimeZone(z.into())),
        "OPEN_SHADE" => Ask::Power(Power::OpenShade),
        "SLEEP_REQUEST" => Ask::Power(Power::Sleep),
        "REBOOT" => Ask::Power(Power::Reboot),
        "POWER_OFF" => Ask::Power(Power::Off),
        _ => Ask::Nothing,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn window(app: &str, page: Option<&str>, locked: Option<bool>) -> Ask { Ask::Window { app: app.into(), page: page.map(Into::into), locked } }
    #[test]
    fn words() {
        assert_eq!(ask("1 HEARTBEAT"), Ask::Alive);
        assert_eq!(ask("1 WINDOW a.b a.b.Main keyguard=0"), window("a.b", Some("a.b.Main"), Some(false)));
        assert_eq!(ask("1 WINDOW a.b keyguard=1"), window("a.b", None, Some(true)));
        assert_eq!(ask("1 WINDOW a.b"), window("a.b", Some(""), None));
        assert_eq!(ask("1 NIGHT 1"), Ask::Night(true));
        assert_eq!(ask("1 STOCK_TEMP a.b speed"), Ask::ForNow { app: "a.b".into(), mode: Mode::Speed });
        assert_eq!(ask("1 STOCK_TEMP a.b slow"), Ask::Nothing);
        assert_eq!(ask("1 OPEN_PANEL started"), Ask::OpenPanel { started: true });
        assert_eq!(ask("1 OPEN_PANEL"), Ask::OpenPanel { started: false });
        assert_eq!(ask("1 SET wifi 1"), Ask::Set(Switch::Wifi, 1));
        assert_eq!(ask("1 SET rotate 7"), Ask::Set(Switch::Rotate, 7));
        assert_eq!(ask("1 SET volume 1"), Ask::Nothing);
        assert_eq!(ask("1 POWER_OFF"), Ask::Power(Power::Off));
        for l in ["", "1", "1 SCREEN_ON", "1 QS_CLICK a/b", "1 WINDOW", "1 NIGHT"] { assert_eq!(ask(l), Ask::Nothing, "{l}"); }
    }
    #[test]
    fn nothing_unchecked_reaches_a_command() {
        assert_eq!(ask("1 LAUNCH com.a/.New$Tab android.intent.action.MAIN"), Ask::Launch { component: "com.a/.New$Tab".into(), action: "android.intent.action.MAIN".into() });
        for l in ["1 LAUNCH com.a android.intent.action.MAIN", "1 LAUNCH com.a/.B a;reboot", "1 LAUNCH com.a/'B a", "1 LAUNCH com.a/.B"] { assert_eq!(ask(l), Ask::Nothing, "{l}"); }
        for z in ["Europe/Paris", "America/Argentina/Buenos_Aires", "UTC", "Etc/GMT+3"] { assert_eq!(ask(&format!("1 TZ_SET {z}")), Ask::TimeZone(z.into()), "{z}"); }
        for z in ["europe/Paris", "A/B/C/D", "Europe//Paris", "Europe/", "Europe/Pa;ris", "Europe/$(x)"] { assert_eq!(ask(&format!("1 TZ_SET {z}")), Ask::Nothing, "{z}"); }
        assert!(package("com.android.chrome") && !package("a b") && !package("a'b") && !package(""));
    }
}

// SPDX-License-Identifier: AGPL-3.0-only
//! What is in front of the user, put together from the events and the helper's `state` file.
use crate::feed::Event;
use epd_engine::{engine::{Front, Pad}, refresh::Style};

const OWN: &str = "com.bookedos.epdsettings";
const PANEL: &str = "QuickPanelActivity";
/// These show their strokes and pages themselves, through the request ring.
const THEMSELVES: [&str; 2] = ["com.bookedos.inknotes", "com.bookedos.reader"];
/// A key was tapped no longer ago than this: typing.
const TYPING_S: f64 = 2.0;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Desk { pub app: String, page: String, pub locked: bool, night: bool, speed: bool, /** When a key of the keyboard was last tapped. */ pub key_at: Option<f64>, pub pad: Option<Pad> }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum News { /** The Quick Panel is up: show it fast. */ Panel, /** It has gone: clean what it leaves behind. */ PanelGone }

fn keyboard(app: &str, page: &str) -> bool { ["inputmethod", ".ime", "keyboard"].iter().any(|k| app.contains(k)) && !page.contains("Activity") }

impl Desk {
    /// Lines `name=value` of the helper. The app only counts until the first event names one: events are quicker.
    pub fn state(&mut self, text: &str) {
        for (name, value) in text.lines().filter_map(|l| l.split_once('=')) {
            match name {
                "fg" if self.app.is_empty() => self.app = value.into(),
                "class" if self.page.is_empty() => self.page = value.into(),
                "stock_mode" => self.speed = value == "speed",
                "night" => self.night = value == "1",
                "locked" => self.locked = value == "1",
                _ => {}
            }
        }
    }
    pub fn event(&mut self, e: Event) -> Option<News> {
        match e {
            Event::Night(on) => { self.night = on; None }
            Event::Window { app, page, locked } => {
                if let Some(l) = locked { self.locked = l; }
                // the shade and the keyboard come over an app without taking its place
                if app == "com.android.systemui" || keyboard(&app, &page) { return None; }
                let was = self.panel();
                if app != self.app { self.key_at = None; self.pad = None; }
                (self.app, self.page) = (app, page);
                match (was, self.panel()) { (_, true) => Some(News::Panel), (true, false) => Some(News::PanelGone), _ => None }
            }
        }
    }
    fn panel(&self) -> bool { self.app == OWN && self.page.contains(PANEL) }
    /// Android draws these into the buffer that is on the screen already: nothing tells of it but the content.
    pub fn silent(&self) -> bool { self.locked || self.app == OWN }
    pub fn front(&self, t: f64) -> Front {
        Front { app: self.app.clone(), pad: self.pad, locked: self.locked,
            follow_pen: !self.app.is_empty() && !self.locked && !self.night && self.app != OWN && !THEMSELVES.contains(&self.app.as_str()) && !self.app.contains("launcher"),
            style: if self.speed { Style::Speed } else { Style::Quality }, typing: self.key_at.is_some_and(|k| t - k < TYPING_S) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn window(d: &mut Desk, app: &str, page: &str) -> Option<News> { d.event(Event::Window { app: app.into(), page: page.into(), locked: Some(false) }) }
    #[test]
    fn the_quick_panel_comes_and_goes() {
        let mut d = Desk::default();
        d.state("fg=com.android.launcher3\nclass=x\nstock_mode=hd\n");
        assert!(!d.front(0.0).follow_pen);
        assert_eq!(window(&mut d, "org.draw", "org.draw.Main"), None);
        assert!(d.front(0.0).follow_pen);
        assert_eq!(window(&mut d, OWN, "com.bookedos.epdsettings.QuickPanelActivity"), Some(News::Panel));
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
}

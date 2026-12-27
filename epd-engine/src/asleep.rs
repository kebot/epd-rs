// SPDX-License-Identifier: AGPL-3.0-only
//! Going to sleep and waking. Asleep, nothing goes to the panel but the sleep picture. Android's first pictures after a wake
//! are the black of its dozing screen: they are waited out.

/// The frames the sleep picture needs at the least; fewer, and it is drawn again.
const FRAMES: i64 = 20;
const LONGEST_S: f64 = 1.5;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Screen { #[default] On, Off { drawn_at: Option<f64>, frames: Option<i64>, tries: u8 }, Waking { since: f64, lit_at: Option<f64>, looked_at: f64 } }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step { Nothing, DrawSleep, /** Look whether the picture is still dark, and say so with `looked`. */ Look, Paint }

impl Screen {
    pub fn set(&mut self, on: bool, t: f64) {
        *self = match (*self, on) {
            (Screen::Off { .. }, true) => Screen::Waking { since: t, lit_at: None, looked_at: 0.0 },
            (Screen::On | Screen::Waking { .. }, false) => Screen::Off { drawn_at: None, frames: None, tries: 0 },
            (s, _) => s,
        }
    }
    pub fn on(&self) -> bool { *self == Screen::On }
    /// The sleep picture was sent at `t`, the panel's counter being at `count` before.
    pub fn drawn(&mut self, t: f64, count: Option<i64>) { if let Screen::Off { drawn_at, frames, tries } = self { (*drawn_at, *frames, *tries) = (Some(t), count, *tries + 1); } }
    pub fn step(&mut self, t: f64, picture_at: f64, count: impl FnOnce() -> Option<i64>) -> Step {
        match self {
            Screen::On => Step::Nothing,
            Screen::Off { drawn_at: None, tries, .. } if *tries < 3 => Step::DrawSleep,
            Screen::Off { drawn_at: Some(at), frames, tries } if t - *at >= 1.0 && *tries < 3 => {
                let moved = frames.zip(count()).is_none_or(|(a, b)| b - a >= FRAMES);
                if moved { *tries = 3; Step::Nothing } else { Step::DrawSleep }
            }
            Screen::Off { .. } => Step::Nothing,
            Screen::Waking { since, lit_at, looked_at } => {
                if t - *since >= LONGEST_S { *self = Screen::On; return Step::Paint; }   // a dark page stays dark
                if picture_at <= *since || t - *looked_at < 0.04 { return Step::Nothing; }
                if lit_at.is_some_and(|l| t - picture_at >= 0.08 || t - l >= 0.5) { *self = Screen::On; return Step::Paint; }
                *looked_at = t;
                Step::Look
            }
        }
    }
    pub fn looked(&mut self, t: f64, dark: bool) { if let Screen::Waking { lit_at, .. } = self { if dark { *lit_at = None } else { lit_at.get_or_insert(t); } } }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_picture_is_drawn_until_the_panel_moved() {
        let mut s = Screen::On;
        s.set(false, 1.0);
        assert_eq!(s.step(1.0, 0.0, || None), Step::DrawSleep);
        s.drawn(1.0, Some(100));
        assert_eq!(s.step(1.5, 0.0, || Some(100)), Step::Nothing);
        assert_eq!(s.step(2.0, 0.0, || Some(100)), Step::DrawSleep);
        s.drawn(2.0, Some(100));
        assert_eq!(s.step(3.0, 0.0, || Some(129)), Step::Nothing);
        assert_eq!(s.step(9.0, 0.0, || Some(100)), Step::Nothing);
    }
    #[test]
    fn a_wake_waits_out_the_black() {
        let mut s = Screen::On;
        s.set(false, 1.0); s.set(true, 2.0);
        assert_eq!(s.step(2.1, 0.5, || None), Step::Nothing);
        assert_eq!(s.step(2.2, 2.15, || None), Step::Look); s.looked(2.2, true);
        assert_eq!(s.step(2.4, 2.35, || None), Step::Look); s.looked(2.4, false);
        assert_eq!(s.step(2.41, 2.35, || None), Step::Nothing);
        assert_eq!(s.step(2.45, 2.35, || None), Step::Paint);
        assert!(s.on());
    }
    #[test]
    fn a_dark_page_is_painted_in_the_end() {
        let mut s = Screen::Waking { since: 2.0, lit_at: None, looked_at: 0.0 };
        assert_eq!(s.step(3.51, 3.4, || None), Step::Paint);
    }
    #[test]
    fn asleep_again_before_awake() {
        let mut s = Screen::Waking { since: 2.0, lit_at: None, looked_at: 0.0 };
        s.set(false, 2.1);
        assert_eq!(s.step(2.1, 2.05, || None), Step::DrawSleep);
    }
}

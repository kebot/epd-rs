// SPDX-License-Identifier: AGPL-3.0-only
//! The pen's events, as the kernel gives them, turned into landings, points and lifts. Events the kernel threw away are made up
//! for: it is asked where the pen is, and what was missed counts as one piece of line.
use crate::host::{Event, PenNow};
use crate::ink::{Point, SUB};
use epd_hal::{H, W};

const SYN: u16 = 0; const KEY: u16 = 1; const ABS: u16 = 3;
const DROPPED: u16 = 3;
const TOUCH: u16 = 0x14a;
const PEN: u16 = 0x140; const RUBBER: u16 = 0x141; const BRUSH: u16 = 0x142;
/// A pen that says nothing for this long has gone, with or without a lift.
const SILENT_S: f64 = 2.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Do {
    Land, Lift,
    /// The app is about to take ink away: rubber end or a barrel button.
    Rub,
    /// The pen is at `at`; the line comes from `from`. `missed`: a piece the kernel lost lies between.
    Point { from: Option<Point>, missed: Option<Point>, at: Point, t: f64 },
}

/// The digitizer's largest values.
#[derive(Clone, Copy, Debug)]
pub struct Digitizer { pub x: i32, pub y: i32 }
impl Digitizer {
    /// Quarter panel pixels.
    fn point(&self, x: i32, y: i32) -> Point {
        let to = |v: i32, side: u32, max: i32| (((v as i64 * side as i64 * SUB as i64 * 2 / (max as i64 + 1) + 1) / 2) as i32).clamp(0, (side as i32 - 1) * SUB);
        (to(x, W, self.x), to(y, H, self.y))
    }
}

pub struct Pen {
    digitizer: Digitizer, raw: (i32, i32), last: Option<Point>, missed: Option<Point>,
    pub pressure: i32, pub down: bool, pub near: bool, rubber: bool, buttons: u8,
    pub down_at: f64, pub up_at: f64,
    /// The last event of any kind, a hovering pen's too.
    pub seen_at: f64,
    /// Where this stroke began, and where it is.
    pub began: Option<Point>, pub at: Option<Point>,
    pub lost: i64, pub found: i64,
}

impl Pen {
    pub fn new(digitizer: Digitizer) -> Pen {
        Pen { digitizer, raw: (-1, -1), last: None, missed: None, pressure: 0, down: false, near: false, rubber: false, buttons: 0, down_at: 0.0, up_at: 0.0, seen_at: 0.0, began: None, at: None, lost: 0, found: 0 }
    }
    /// Rubs out rather than draws.
    pub fn rubs(&self) -> bool { self.rubber || self.buttons != 0 }
    /// The pen went silent while down: it counts as lifted. Only without events waiting.
    pub fn gone(&mut self, t: f64) -> bool {
        let gone = self.down && t - self.seen_at > SILENT_S;
        if gone { (self.down, self.near, self.buttons, self.up_at) = (false, false, 0, t); }
        gone
    }
    fn touch(&mut self, down: bool, t: f64) -> Option<Do> {
        if down == self.down { return None; }
        self.down = down;
        (self.last, self.missed) = (None, None);
        if down { (self.began, self.at, self.down_at) = (None, None, t); Some(Do::Land) } else { self.up_at = t; Some(Do::Lift) }
    }
    /// One event at time `t`. `ask` is called only after the kernel lost some.
    pub fn event(&mut self, e: Event, t: f64, ask: impl FnOnce() -> Option<PenNow>) -> Option<Do> {
        self.seen_at = t;
        match (e.kind, e.code) {
            (ABS, 0) => { self.raw.0 = e.value; None }
            (ABS, 1) => { self.raw.1 = e.value; None }
            (ABS, 24) => { self.pressure = e.value; None }
            (KEY, TOUCH) => self.touch(e.value != 0, t),
            (KEY, PEN | BRUSH) => { self.near = e.value != 0; None }
            (KEY, RUBBER) => { let was = self.rubber; self.rubber = e.value != 0; self.near = self.rubber; (self.rubber && !was).then_some(Do::Rub) }
            (KEY, 0x14b | 0x14c) => {   // both barrel buttons apart, so letting one go does not cancel the other
                let (bit, was) = (1 << (e.code - 0x14b), self.buttons);
                if e.value != 0 { self.buttons |= bit } else { self.buttons &= !bit }
                (was == 0 && self.buttons != 0).then_some(Do::Rub)
            }
            (SYN, DROPPED) => {
                self.lost += 1;
                if self.down && self.last.is_some() { self.missed = self.last; }
                self.last = None;
                let now = ask()?;
                (self.raw, self.pressure, self.near) = ((now.x, now.y), now.pressure, now.near);
                if now.down != self.down { self.found += 1; }
                self.touch(now.down, t)
            }
            (SYN, _) if self.down && self.raw.0 >= 0 && self.raw.1 >= 0 => {
                let at = self.digitizer.point(self.raw.0, self.raw.1);
                let p = Do::Point { from: self.last, missed: self.missed.take(), at, t: e.t };
                self.began.get_or_insert(at);
                (self.last, self.at) = (Some(at), Some(at));
                Some(p)
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn pen() -> Pen { Pen::new(Digitizer { x: W as i32 - 1, y: H as i32 - 1 }) }
    fn feed(p: &mut Pen, ev: &[(u16, u16, i32)], now: Option<PenNow>) -> Vec<Do> { ev.iter().filter_map(|e| p.event(Event { t: 1.0, kind: e.0, code: e.1, value: e.2 }, 1.0, || now)).collect() }

    #[test]
    fn a_stroke() {
        let mut p = pen();
        assert_eq!(feed(&mut p, &[(KEY, BRUSH, 1), (ABS, 0, 10), (ABS, 1, 20), (SYN, 0, 0)], None), vec![]);
        let d = feed(&mut p, &[(KEY, TOUCH, 1), (SYN, 0, 0), (ABS, 0, 12), (SYN, 0, 0), (KEY, TOUCH, 0), (SYN, 0, 0)], None);
        assert_eq!(d, vec![Do::Land, Do::Point { from: None, missed: None, at: (40, 80), t: 1.0 }, Do::Point { from: Some((40, 80)), missed: None, at: (48, 80), t: 1.0 }, Do::Lift]);
    }
    #[test]
    fn lost_events_leave_one_piece_to_bridge() {
        let mut p = pen();
        feed(&mut p, &[(ABS, 0, 10), (ABS, 1, 20), (KEY, TOUCH, 1), (SYN, 0, 0)], None);
        let now = Some(PenNow { x: 100, y: 20, pressure: 9, near: true, down: true });
        assert_eq!(feed(&mut p, &[(SYN, DROPPED, 0), (SYN, 0, 0)], now), vec![Do::Point { from: None, missed: Some((40, 80)), at: (400, 80), t: 1.0 }]);
        assert_eq!(p.found, 0);
    }
    #[test]
    fn a_lost_landing_or_lift_is_made_up_for() {
        let mut p = pen();
        let now = |down| Some(PenNow { x: 100, y: 20, pressure: 9, near: true, down });
        assert_eq!(feed(&mut p, &[(SYN, DROPPED, 0)], now(true)), vec![Do::Land]);
        assert_eq!(feed(&mut p, &[(SYN, DROPPED, 0)], now(false)), vec![Do::Lift]);
        assert_eq!((p.found, p.lost), (2, 2));
    }
    #[test]
    fn one_button_let_go_does_not_cancel_the_other() {
        let mut p = pen();
        assert_eq!(feed(&mut p, &[(KEY, 0x14b, 1), (KEY, 0x14c, 1), (KEY, 0x14b, 0)], None), vec![Do::Rub]);
        assert!(p.rubs());
        feed(&mut p, &[(KEY, 0x14c, 0)], None);
        assert!(!p.rubs());
    }
    #[test]
    fn a_silent_pen_is_gone() {
        let mut p = pen();
        feed(&mut p, &[(KEY, TOUCH, 1)], None);
        assert!(!p.gone(2.9) && p.gone(3.1) && !p.down && !p.gone(9.0));
    }
}

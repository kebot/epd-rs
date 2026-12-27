// SPDX-License-Identifier: AGPL-3.0-only
//! The finger on the glass, from the touch screen's events. Only what the engine decides by: is one down, does it move, was
//! it a tap. Android itself gets the same events and does the rest.
use crate::host::Event;

/// Less movement than this is a tap, panel pixels.
const TAP_PX: i32 = 3;
/// A finger that rolls a little drags nothing.
const DRAG_PX: i32 = 48;
/// A finger that says nothing for this long has gone.
const SILENT_S: f64 = 2.0;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Touch {
    slot: usize, ids: [Option<i32>; 10], at: (i32, i32), from: (i32, i32),
    /// One finger is down.
    pub down: bool,
    /// It has moved since it came down: a scroll, not a tap.
    pub moved: bool,
    /// Far enough to take the page along.
    pub dragged: bool,
    pub down_at: f64, pub up_at: f64, pub moved_at: f64, seen_at: f64,
    pub taps: u32,
}

impl Touch {
    pub fn gone(&mut self, t: f64) { if self.down && t - self.seen_at > SILENT_S { self.ids = [None; 10]; self.lift(t); } }
    fn lift(&mut self, t: f64) { self.down = false; self.up_at = t; if !self.moved { self.taps += 1; } }
    pub fn event(&mut self, e: Event, t: f64) {
        self.seen_at = t;
        match (e.kind, e.code) {
            (3, 0x2f) => self.slot = (e.value.max(0) as usize).min(9),
            (3, 0x39) => self.ids[self.slot] = (e.value >= 0).then_some(e.value),
            (3, 0x35) if self.slot == 0 => self.at.0 = e.value,
            (3, 0x36) if self.slot == 0 => self.at.1 = e.value,
            (0, 3) => { self.ids = [None; 10]; if self.down { self.lift(t); } }   // events were lost: the next one begins anew
            (0, _) => {
                let one = self.ids[0].is_some() && self.ids.iter().flatten().count() == 1;
                if one && !self.down { (self.down, self.moved, self.dragged, self.down_at, self.from) = (true, false, false, t, self.at); }
                else if !one && self.down { self.lift(t); }
                else if one {
                    let far = (self.at.0 - self.from.0).abs().max((self.at.1 - self.from.1).abs());
                    self.moved |= far > TAP_PX;
                    self.dragged |= far > DRAG_PX;
                    if self.moved { self.moved_at = t; }
                }
            }
            _ => {}
        }
    }
    /// Where the first finger is, in the touch screen's own measure.
    pub fn at(&self) -> (i32, i32) { self.at }
    /// A tap ended, or is still down, no longer ago than `s`.
    pub fn tapped(&self, t: f64, s: f64) -> bool { !self.moved && self.down_at > 0.0 && (self.down || t - self.up_at < s) }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn feed(q: &mut Touch, t: f64, ev: &[(u16, u16, i32)]) { for e in ev { q.event(Event { t, kind: e.0, code: e.1, value: e.2 }, t); } }
    #[test]
    fn a_tap_and_a_drag() {
        let mut q = Touch::default();
        feed(&mut q, 1.0, &[(3, 0x39, 5), (3, 0x35, 100), (3, 0x36, 100), (0, 0, 0)]);
        feed(&mut q, 1.1, &[(3, 0x35, 102), (0, 0, 0), (3, 0x39, -1), (0, 0, 0)]);
        assert!(!q.down && q.taps == 1 && q.tapped(1.5, 0.8) && !q.tapped(2.0, 0.8));
        feed(&mut q, 2.0, &[(3, 0x39, 6), (0, 0, 0), (3, 0x36, 200), (0, 0, 0)]);
        assert!(q.down && q.moved && !q.tapped(2.0, 0.8));
    }
    #[test]
    fn two_fingers_are_no_scroll_and_a_silent_one_has_gone() {
        let mut q = Touch::default();
        feed(&mut q, 1.0, &[(3, 0x39, 5), (0, 0, 0), (3, 0x2f, 1), (3, 0x39, 6), (0, 0, 0)]);
        assert!(!q.down);
        let mut q = Touch::default();
        feed(&mut q, 1.0, &[(3, 0x39, 5), (0, 0, 0)]);
        q.gone(2.9); assert!(q.down);
        q.gone(3.1); assert!(!q.down);
    }
}

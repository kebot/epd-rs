// SPDX-License-Identifier: AGPL-3.0-only
//! The display loop's pace: how soon it looks again, and what counts as a tap on the keyboard. Time in, answers out.
use epd_engine::{Picture, H, W};

/// After something happened, the loop stays quick this long.
const QUICK_S: f64 = 6.0;
/// How often a picture that changes inside its buffer is sampled: quick, and at rest.
const INSIDE_S: (f64, f64) = (0.25, 1.0);
/// The keyboard covers this part of the touch screen's long side, from its far end, in hundredths.
const KEYS_FROM: i32 = 45;

pub struct Pace { active_at: f64, inside_at: f64, down_at: f64, keys_from: i32, /** BookedKeyboard says its keys are up. */ pub keys_shown: bool }

impl Pace {
    /// `touch_length`: how far the touch screen's X runs (down the page).
    pub fn new(t: f64, touch_length: i32) -> Pace { Pace { active_at: t, inside_at: f64::MIN, down_at: 0.0, keys_from: touch_length * KEYS_FROM / 100, keys_shown: false } }
    /// Something happened.
    pub fn active(&mut self, t: f64) { self.active_at = t; }
    /// The finger that came down last, at `down_at`, at `x` along the touch screen. True: a new touch on the keyboard's keys.
    pub fn touched(&mut self, t: f64, down_at: f64, x: i32) -> bool {
        if down_at <= self.down_at { return false; }
        (self.down_at, self.active_at) = (down_at, t);
        self.keys_shown && x >= self.keys_from
    }
    /// Time to sample a picture that may change without a new buffer?
    pub fn look_inside(&mut self, t: f64) -> bool {
        let every = if t - self.active_at < QUICK_S { INSIDE_S.0 } else { INSIDE_S.1 };
        let due = t - self.inside_at >= every;
        if due { self.inside_at = t; }
        due
    }
    /// How long nothing has happened.
    pub fn quiet(&self, t: f64) -> f64 { t - self.active_at }
}

/// A sample of the whole picture: every eighth pixel of every eighth row. Two that differ: it changed.
pub fn sample(p: &Picture) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for y in (0..H).step_by(8) { for px in p.row(0, y, W).as_chunks::<32>().0 { h = (h ^ px[1] as u64).wrapping_mul(0x100_0000_01b3); } }
    h
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn quick_after_something_happened() {
        let mut p = Pace::new(0.0, 1000);
        assert!(p.look_inside(0.0) && !p.look_inside(0.2) && p.look_inside(0.25));
        assert!(p.look_inside(7.0) && !p.look_inside(7.25) && !p.look_inside(7.9) && p.look_inside(8.0));   // quiet since 0: once a second
        p.active(9.0);
        assert!(p.look_inside(9.25) && p.quiet(10.0) == 1.0);
    }
    #[test]
    fn a_tap_on_the_keys() {
        let mut p = Pace::new(0.0, 1000);
        assert!(!p.touched(1.0, 1.0, 900));                     // no keyboard up
        p.keys_shown = true;
        assert!(p.touched(2.0, 2.0, 900) && !p.touched(2.1, 2.0, 900));   // the same touch, once
        assert!(!p.touched(3.0, 3.0, 400) && p.quiet(3.0) == 0.0);       // above the keys, but something happened
        assert!(p.touched(4.0, 4.0, 450));
    }
    #[test]
    fn a_sample_sees_a_change() {
        let pitch = W as usize * 4;
        let mut px = vec![255u8; pitch * H as usize];
        let a = sample(&Picture::new(&mut px, pitch));
        px[8 * pitch + 32 * 4 + 1] = 0;                        // a sampled pixel
        let b = sample(&Picture::new(&mut px, pitch));
        px[pitch + 1] = 0;                                     // row 1: not sampled
        assert!(a != b && b == sample(&Picture::new(&mut px, pitch)));
    }
}

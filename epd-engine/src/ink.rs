// SPDX-License-Identifier: AGPL-3.0-only
//! The ink the engine draws itself, before the app does: in our own apps, inside the area they announce. A mask holds the
//! strokes, and is stamped into whichever buffer is on the screen right before each send. A short tail runs ahead of the pen;
//! it lives only in the buffers and is taken back.
use crate::{area::{around, common, union, Region}, host::BufferId};
use crate::{Picture, Rect, H, W};
use std::collections::HashMap;

/// Pen positions here are in quarter pixels.
pub const SUB: i32 = 4;
pub type Point = (i32, i32);
/// The widest nib, half its width.
pub const NIB_MAX: i32 = 12;
const SIDE: usize = 2 * NIB_MAX as usize + 1;
const TAIL_MAX: u32 = 64;

/// What an app says about the pen in its writing area.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Brush {
    /// Half the width in pixels at full pressure, 1 to 12.
    pub half_width: i32,
    pub follows_pressure: bool,
    /// Darkness from light to firm pressure, 1 to 255. Less than 255 is drawn as dots.
    pub tone: (i32, i32),
    /// White ink on a black page.
    pub white: bool,
}
impl Default for Brush { fn default() -> Self { Brush { half_width: 3, follows_pressure: true, tone: (255, 255), white: false } } }

impl Brush {
    /// Dots out of 64 that this pressure sets.
    fn dots(&self, pressure: i32) -> u8 {
        if self.tone == (255, 255) { return 64; }
        let band = if pressure > 0 { ((pressure as f64 / 4096.0 - 0.30) / 0.42).clamp(0.0, 1.0) } else { 0.5 };
        let tone = self.tone.0 + ((self.tone.1 - self.tone.0) as f64 * band + 0.5) as i32;
        ((tone * 64 + 127) / 255) as u8
    }
}

const DOTS: [u8; 64] = [
    0, 32, 8, 40, 2, 34, 10, 42, 48, 16, 56, 24, 50, 18, 58, 26, 12, 44, 4, 36, 14, 46, 6, 38, 60, 28, 52, 20, 62, 30, 54, 22,
    3, 35, 11, 43, 1, 33, 9, 41, 51, 19, 59, 27, 49, 17, 57, 25, 15, 47, 7, 39, 13, 45, 5, 37, 63, 31, 55, 23, 61, 29, 53, 21];

/// Round nibs: how much of each pixel a disc covers, by radius and by where in the pixel its centre is.
struct Nibs { cover: Vec<[[u8; SIDE]; SIDE]>, radius: Vec<f64>, max: i32 }
impl Nibs {
    fn new() -> Nibs {
        let radius: Vec<f64> = (0..=NIB_MAX + 1).map(|h| {   // of the disc with as many pixels as the plain one of this half width
            let h = h.min(NIB_MAX);
            let n = (-h - 1..=h + 1).flat_map(|y| (-h - 1..=h + 1).map(move |x| (x * x + y * y) as f64)).filter(|d| *d <= (h as f64 + 0.5).powi(2)).count();
            (n as f64 / std::f64::consts::PI).sqrt()
        }).collect();
        let max = ((radius[NIB_MAX as usize] * 4.0) as i32 + 2).min(4 * NIB_MAX + 8);
        let mut cover = vec![[[0; SIDE]; SIDE]; (max as usize + 1) * 16];
        for q in 4..=max {
            let r2 = (q as f64 / 4.0).powi(2);
            let lim = ((q as f64 / 4.0 + 0.9999) as i32 + 1).min(NIB_MAX);
            for (k, nib) in cover[q as usize * 16..][..16].iter_mut().enumerate() {
                let (fx, fy) = ((k % 4) as f64 / 4.0, (k / 4) as f64 / 4.0);
                for dy in -lim..=lim { for dx in -lim..=lim {
                    let hits = (0..64).filter(|i| {
                        let ex = dx as f64 - 0.5 + ((i % 8) as f64 + 0.5) / 8.0 - fx;
                        let ey = dy as f64 - 0.5 + ((i / 8) as f64 + 0.5) / 8.0 - fy;
                        ex * ex + ey * ey <= r2
                    }).count();
                    nib[(dy + NIB_MAX) as usize][(dx + NIB_MAX) as usize] = (hits * 255 / 64) as u8;
                } }
            }
        }
        Nibs { cover, radius, max }
    }
    /// The radius in quarter pixels for a brush at this pressure.
    fn size(&self, b: &Brush, pressure: i32) -> i32 {
        let w = b.half_width.clamp(1, NIB_MAX) as f64;
        let x = if b.follows_pressure { (w * if pressure > 0 { pressure } else { 2048 } as f64 / 4096.0).max(1.0).min(w) } else { w };
        let h = x as usize;
        let next = (h + 1).min(NIB_MAX as usize);
        let r = self.radius[h] + (x - h as f64) * (self.radius[next] - self.radius[h]);
        ((r * 4.0 + 0.5) as i32).clamp(4, self.max)
    }
    /// How far from its centre a nib reaches, pixels.
    fn reach(size: i32) -> i32 { ((size + 3) / 4 + 1).min(NIB_MAX) }
    /// Calls `f(x, y, cover)` for every pixel under the nib at a point.
    fn dab(&self, size: i32, dots: u8, at: Point, mut f: impl FnMut(u32, u32, u8)) {
        let (cx, cy, lim) = (at.0 / SUB, at.1 / SUB, Self::reach(size));
        let nib = &self.cover[size as usize * 16 + (at.1 % SUB * 4 + at.0 % SUB) as usize];
        for dy in -lim..=lim {
            let y = cy + dy;
            if y < 0 || y >= H as i32 { continue; }
            for dx in -lim..=lim {
                let (x, c) = (cx + dx, nib[(dy + NIB_MAX) as usize][(dx + NIB_MAX) as usize]);
                if c == 0 || x < 0 || x >= W as i32 || (dots < 64 && DOTS[((y & 7) << 3 | (x & 7)) as usize] >= dots) { continue; }
                f(x as u32, y as u32, c);
            }
        }
    }
}

struct Tail { at: Rect, cover: Vec<u8>, id: u32 }

pub struct Ink {
    nibs: Nibs, mask: Vec<u8>, inked: Region,
    tail: Option<Tail>, tails: u32,
    /// What a tail covered up: by buffer and pixel, the grey before and which tail.
    under: HashMap<(BufferId, u32, u32), (u8, u32)>,
    /// The last two different samples, for the pen's speed.
    samples: [Option<(Point, f64)>; 2],
    size: i32, dots: u8,
    /// The tail's length: this far ahead in time, never more than so many pixels. 0 = none.
    pub lead_ms: i32, pub lead_px: i32,
    pub tails_drawn: i64,
}

fn darken(px: &mut [u8], cover: u8, white: bool) -> bool {
    let v = if white { cover } else { 255 - cover };
    if if white { v <= px[0] } else { v >= px[0] } { return false; }
    px[..3].fill(v); px[3] = 255;
    true
}

impl Default for Ink { fn default() -> Self { Self::new() } }
impl Ink {
    pub fn new() -> Ink {
        Ink { nibs: Nibs::new(), mask: vec![0; (W * H) as usize], inked: Region::default(), tail: None, tails: 0, under: HashMap::new(), samples: [None; 2], size: 4, dots: 64, lead_ms: 12, lead_px: 18, tails_drawn: 0 }
    }
    /// Draws from the last point to this one. Returns the box that changed.
    pub fn line(&mut self, from: Point, to: Point, pressure: i32, brush: &Brush) -> Option<Rect> {
        let (dx, dy) = (to.0 - from.0, to.1 - from.1);
        let steps = (dx.abs().max(dy.abs()) / SUB).max(1);
        if steps > 512 { return None; }   // a jump this large is not a stroke
        (self.size, self.dots) = (self.nibs.size(brush, pressure), brush.dots(pressure));
        // rounded: cutting off drew every centre towards the start
        let along = |a: i32, d: i32, i: i32| (a + ((d as i64 * 2 * i as i64 + (if d >= 0 { steps } else { -steps }) as i64) / (2 * steps) as i64) as i32).max(0);
        for i in 0..=steps {
            let mask = &mut self.mask;
            self.nibs.dab(self.size, self.dots, (along(from.0, dx, i), along(from.1, dy, i)), |x, y, c| { let m = &mut mask[(y * W + x) as usize]; *m = c.max(*m); });
        }
        let at = around((from.0 / SUB, from.1 / SUB), (to.0 / SUB, to.1 / SUB), Nibs::reach(self.size))?;
        self.inked.add(at);
        Some(at)
    }
    /// A sample's true time, for the speed.
    pub fn sample(&mut self, at: Point, t: f64) { if self.samples[1].is_none_or(|s| s.0 != at) { self.samples = [self.samples[1], Some((at, t))]; } }
    /// The pen was lifted or put down: no speed yet.
    pub fn new_stroke(&mut self) { self.samples = [None; 2]; }
    /// Puts a short tail ahead of the pen, unless it would end where `allowed` says no. Returns its box.
    pub fn lead(&mut self, allowed: impl Fn(i32, i32) -> bool) -> Option<Rect> {
        let [Some((a, ta)), Some((b, tb))] = self.samples else { return None };
        let dt = tb - ta;
        if self.lead_ms <= 0 || !(0.0015..=0.03).contains(&dt) { return None; }   // too close or too old to read a speed from
        let (vx, vy) = ((b.0 - a.0) as f64 / dt, (b.1 - a.1) as f64 / dt);
        let speed = vx.hypot(vy) / SUB as f64;
        let ahead = self.lead_ms as f64 / 1000.0;
        if speed < 120.0 || speed * ahead < 1.0 { return None; }   // slow or stopping: nothing to lead
        let k = ahead * (self.lead_px as f64 / (speed * ahead)).min(1.0);
        let end = (b.0 + (vx * k) as i32, b.1 + (vy * k) as i32);
        let at = around((b.0 / SUB, b.1 / SUB), (end.0 / SUB, end.1 / SUB), Nibs::reach(self.size))?;
        if at.w > TAIL_MAX || at.h > TAIL_MAX || !allowed(end.0 / SUB, end.1 / SUB) { return None; }
        let mut cover = vec![0; (at.w * at.h) as usize];
        let steps = ((end.0 - b.0).abs().max((end.1 - b.1).abs()) / SUB).max(1);
        for i in 1..=steps {
            let p = (b.0 + (end.0 - b.0) * i / steps, b.1 + (end.1 - b.1) * i / steps);
            if p.0 < 0 || p.1 < 0 { continue; }
            self.nibs.dab(self.size, self.dots, p, |x, y, c| if x >= at.x && y >= at.y && x < at.x + at.w && y < at.y + at.h { let m = &mut cover[((y - at.y) * at.w + x - at.x) as usize]; *m = c.max(*m); });
        }
        self.tails = self.tails.wrapping_add(1);
        self.tails_drawn += 1;
        self.tail = Some(Tail { at, cover, id: self.tails });
        Some(at)
    }
    /// The tail gives way to real ink, or to none. Returns its box, to be sent again.
    pub fn take_back(&mut self) -> Option<Rect> { self.tail.take().map(|t| t.at) }

    /// The part of a buffer `stamp` may change for a send of `at`; none if there is nothing to stamp.
    pub fn stamps(&self, buffer: BufferId, at: Rect) -> Option<Rect> {
        if self.inked.get().is_none() && self.tail.is_none() && self.under.is_empty() { return None; }
        let live = self.tail.as_ref().map(|t| t.id);
        Some(self.under.iter().filter(|(k, v)| k.0 == buffer && Some(v.1) != live).fold(at, |r, (k, _)| union(r, Rect { x: k.1, y: k.2, w: 1, h: 1 })))
    }
    /// Brings our ink inside `at` into a buffer, and old tails out of it.
    pub fn stamp(&mut self, buffer: BufferId, at: Rect, white: bool, p: &mut Picture) {
        let live = self.tail.as_ref().map(|t| t.id);
        // Another buffer's old tail is forgotten: Android draws that buffer anew before it shows it again, and an old grey
        // written later could cover something newer.
        self.under.retain(|k, v| { if Some(v.1) == live { return true; } else if k.0 == buffer { p.set(k.1, k.2, v.0); } false });
        if let Some(r) = self.inked.get().and_then(|i| common(i, at)) {
            for y in r.y..r.y + r.h {
                let mask = &self.mask[(y * W + r.x) as usize..][..r.w as usize];
                for (px, c) in p.row_mut(r.x, y, r.w).as_chunks_mut::<4>().0.iter_mut().zip(mask) { if *c > 0 { darken(px, *c, white); } }
            }
        }
        let Some(tail) = &self.tail else { return };
        let Some(r) = common(tail.at, at) else { return };
        for y in r.y..r.y + r.h { for x in r.x..r.x + r.w {
            let c = tail.cover[((y - tail.at.y) * tail.at.w + x - tail.at.x) as usize];
            if c == 0 || self.mask[(y * W + x) as usize] >= c { continue; }
            let px = p.row_mut(x, y, 1);
            let before = px[0];
            if darken(px, c, white) { self.under.entry((buffer, x, y)).or_insert((before, tail.id)); }
        } }
    }
    /// The app has drawn the strokes itself, or takes some away: our copy must not come back over them.
    pub fn clear(&mut self) {
        let Some(r) = self.inked.take() else { return };
        for y in r.y..r.y + r.h { self.mask[(y * W + r.x) as usize..][..r.w as usize].fill(0); }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const PITCH: usize = W as usize * 4;
    fn page() -> Vec<u8> { vec![255; PITCH * H as usize] }

    #[test]
    fn harder_is_wider_and_never_thinner_than_a_pixel() {
        let n = Nibs::new();
        let b = Brush::default();
        let s: Vec<i32> = [1, 1000, 2048, 3000, 4096].iter().map(|p| n.size(&b, *p)).collect();
        assert!(s.is_sorted() && s[0] >= 4 && s[4] > s[1], "{s:?}");
        assert_eq!(n.size(&Brush { follows_pressure: false, ..b }, 1), s[4]);
    }
    #[test]
    fn a_line_has_no_gap_and_goes_again() {
        let mut ink = Ink::new();
        let at = ink.line((400, 400), (2400, 1000), 2048, &Brush::default()).unwrap();
        let mut px = page();
        let mut p = Picture::new(&mut px, PITCH);
        ink.stamp(1, at, false, &mut p);
        for x in 100..600 { let y = 100 + (x - 100) * 3 / 10; assert!((y - 1..=y + 1).any(|y| p.luma(x, y) < 64), "gap at {x}"); }
        ink.clear();
        assert!(ink.mask.iter().all(|m| *m == 0) && ink.stamps(1, at).is_none());
    }
    #[test]
    fn a_tail_leaves_every_buffer_as_it_was() {
        let mut ink = Ink::new();
        let mut px = [page(), page()];
        for (i, b) in px.iter_mut().enumerate() { for x in 480..560 { Picture::new(b, PITCH).set(x, 401, 90 + i as u8); } }
        let before = px.clone();
        ink.sample((1920, 1604), 1.0); ink.sample((1960, 1604), 1.005);
        let at = ink.lead(|_, _| true).unwrap();
        assert!(at.w <= 18 + 2 * 3 + 1);
        for (i, b) in px.iter_mut().enumerate() { for _ in 0..2 { ink.stamp(i as u32, at, false, &mut Picture::new(b, PITCH)); } }
        assert!(px[0] != before[0] && px[1] != before[1]);
        ink.take_back();
        let area = ink.stamps(0, Rect { x: 0, y: 0, w: 1, h: 1 }).unwrap();
        assert!(common(area, at) == Some(area) || area.x == 0);
        ink.stamp(0, at, false, &mut Picture::new(&mut px[0], PITCH));
        assert!(px[0].as_chunks::<4>().0.iter().zip(before[0].as_chunks::<4>().0).all(|(a, b)| a[..3] == b[..3]));
        assert!(ink.under.is_empty(), "the other buffer's tail is forgotten");
    }
    #[test]
    fn no_tail_when_slow_old_or_not_allowed() {
        let mut ink = Ink::new();
        for (d, dt, allowed) in [(1, 0.005, true), (40, 0.05, true), (40, 0.0005, true), (40, 0.005, false)] {
            ink.new_stroke(); ink.sample((1000, 1000), 1.0); ink.sample((1000 + d, 1000), 1.0 + dt);
            assert!(ink.lead(|_, _| allowed).is_none());
        }
    }
    #[test]
    fn a_light_tone_is_dots_and_white_ink_only_lightens() {
        let mut ink = Ink::new();
        let half = Brush { tone: (128, 128), follows_pressure: false, half_width: 8, ..Brush::default() };
        let at = ink.line((4000, 4000), (4400, 4000), 2048, &half).unwrap();
        let set = (at.y..at.y + at.h).flat_map(|y| (at.x..at.x + at.w).map(move |x| (x, y))).filter(|(x, y)| ink.mask[(y * W + x) as usize] == 255).count();
        let all = (at.w * at.h) as usize;
        assert!((all / 5..all / 2).contains(&set), "{set} of {all}");
        let mut px = page();
        ink.stamp(1, at, true, &mut Picture::new(&mut px, PITCH));
        assert!(px.iter().all(|b| *b == 255));
    }
}

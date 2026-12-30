// SPDX-License-Identifier: AGPL-3.0-only
//! Boxes, and the two grids laid over the panel: tiles (32 pixels, what the pen is sent in) and blocks (8, what is compared).
use crate::{Rect, H, W};

/// The box round a and b, both ends included, grown by `pad` and cut to the panel.
pub fn around(a: (i32, i32), b: (i32, i32), pad: i32) -> Option<Rect> {
    let (l, t) = ((a.0.min(b.0) - pad).max(0), (a.1.min(b.1) - pad).max(0));
    let (r, u) = ((a.0.max(b.0) + pad).min(W as i32 - 1), (a.1.max(b.1) + pad).min(H as i32 - 1));
    (r >= l && u >= t).then(|| Rect { x: l as u32, y: t as u32, w: (r - l + 1) as u32, h: (u - t + 1) as u32 })
}

pub fn union(a: Rect, b: Rect) -> Rect {
    let (x, y) = (a.x.min(b.x), a.y.min(b.y));
    Rect { x, y, w: (a.x + a.w).max(b.x + b.w) - x, h: (a.y + a.h).max(b.y + b.h) - y }
}

pub fn common(a: Rect, b: Rect) -> Option<Rect> {
    let (x, y, r, u) = (a.x.max(b.x), a.y.max(b.y), (a.x + a.w).min(b.x + b.w), (a.y + a.h).min(b.y + b.h));
    (r > x && u > y).then(|| Rect { x, y, w: r - x, h: u - y })
}

/// A box that grows with what is added to it.
#[derive(Clone, Copy, Debug, Default)]
pub struct Region(Option<Rect>);
impl Region {
    pub fn add(&mut self, r: Rect) { self.0 = Some(self.0.map_or(r, |a| union(a, r))); }
    pub fn get(&self) -> Option<Rect> { self.0 }
    pub fn take(&mut self) -> Option<Rect> { self.0.take() }
}

pub const TILE: u32 = 32;
pub const TILES_X: usize = W.div_ceil(TILE) as usize;
pub const TILES_Y: usize = H.div_ceil(TILE) as usize;
pub const BLOCK: u32 = 8;
pub const BLOCKS_X: usize = W.div_ceil(BLOCK) as usize;
/// 1860 is 232.5 blocks: the last row is 4 pixels high.
pub const BLOCKS_Y: usize = H.div_ceil(BLOCK) as usize;

/// Some cells of a grid, last column and row included.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cells { pub l: usize, pub t: usize, pub r: usize, pub b: usize }
impl Cells {
    pub const fn one(x: usize, y: usize) -> Cells { Cells { l: x, t: y, r: x, b: y } }
    /// The cells of `side` pixels a box touches.
    pub fn of(r: Rect, side: u32) -> Cells { Cells { l: (r.x / side) as usize, t: (r.y / side) as usize, r: ((r.x + r.w - 1) / side) as usize, b: ((r.y + r.h - 1) / side) as usize } }
    pub fn join(self, o: Cells) -> Cells { Cells { l: self.l.min(o.l), t: self.t.min(o.t), r: self.r.max(o.r), b: self.b.max(o.b) } }
    pub fn grown(self, wide: usize, high: usize) -> Cells { Cells { l: self.l.saturating_sub(1), t: self.t.saturating_sub(1), r: (self.r + 1).min(wide - 1), b: (self.b + 1).min(high - 1) } }
    pub fn count(self) -> usize { (self.r - self.l + 1) * (self.b - self.t + 1) }
    pub fn iter(self) -> impl Iterator<Item = (usize, usize)> { (self.t..=self.b).flat_map(move |y| (self.l..=self.r).map(move |x| (x, y))) }
    /// Fewer than `gap` free cells between the two.
    pub fn near(self, o: Cells, gap: usize) -> bool { self.l <= o.r + gap && o.l <= self.r + gap && self.t <= o.b + gap && o.t <= self.b + gap }
    /// In pixels, cut to the panel.
    pub fn pixels(self, side: u32) -> Rect {
        let (x, y) = (self.l as u32 * side, self.t as u32 * side);
        Rect { x, y, w: ((self.r as u32 + 1) * side).min(W) - x, h: ((self.b as u32 + 1) * side).min(H) - y }
    }
}

/// Marked cells as boxes: those with fewer than `gap` free cells between them share one. Beyond `max` boxes everything goes
/// into one. Every marked cell is in exactly one.
pub fn group(marked: impl Fn(usize, usize) -> bool, wide: usize, high: usize, gap: usize, max: usize) -> Vec<Cells> {
    let mut q: Vec<Cells> = vec![];
    for y in 0..high {
        let mut x = 0;
        while x < wide {
            if !marked(x, y) { x += 1; continue; }
            let mut a = Cells::one(x, y);
            while a.r + 1 < wide && marked(a.r + 1, y) { a.r += 1; }
            x = a.r + 1;
            while let Some(k) = q.iter().position(|o| q.len() >= max || o.near(a, gap)) { a = a.join(q.swap_remove(k)); }
            q.push(a);
        }
    }
    q
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn grids_cover_the_panel() {
        assert_eq!((TILES_X, TILES_Y, BLOCKS_X, BLOCKS_Y), (78, 59, 310, 233));
        assert_eq!(Cells::of(Rect::ALL, TILE), Cells { l: 0, t: 0, r: 77, b: 58 });
        assert_eq!(Cells { l: 77, t: 58, r: 77, b: 58 }.pixels(TILE), Rect { x: 2464, y: 1856, w: 16, h: 4 });
    }
    #[test]
    fn around_is_cut_to_the_panel() {
        assert_eq!(around((5, 5), (2, 9), 10), Some(Rect { x: 0, y: 0, w: 16, h: 20 }));
        assert_eq!(around((-50, 5), (-40, 9), 10), None);
    }
    #[test]
    fn groups_hold_every_marked_cell_once_and_stay_apart() {
        let mut seed = 7u64;
        for round in 0..3000 {
            let mut m = [[false; 24]; 16];
            for _ in 0..round % 30 { seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407); m[(seed >> 40) as usize % 16][(seed >> 50) as usize % 24] = true; }
            for max in [2, 64] {
                let q = group(|x, y| m[y][x], 24, 16, 2, max);
                assert!(q.len() <= max);
                for (y, row) in m.iter().enumerate() { for (x, &on) in row.iter().enumerate() { let n = q.iter().filter(|c| c.near(Cells::one(x, y), 0)).count(); assert!(n <= 1 && (!on || n == 1)); } }
                for (i, a) in q.iter().enumerate() { for b in &q[i + 1..] { assert!(!a.near(*b, 2)); } }
            }
        }
    }
}

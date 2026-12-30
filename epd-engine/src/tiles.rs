// SPDX-License-Identifier: AGPL-3.0-only
//! Which tiles are to be sent, and which were just sent. Nothing marked is ever dropped: a tile held back goes with a later send.
use crate::area::{common, group, Cells, TILE, TILES_X, TILES_Y};
use crate::Rect;

const N: usize = TILES_X * TILES_Y;
const _: () = assert!(TILES_X <= u128::BITS as usize);
const fn i(x: usize, y: usize) -> usize { y * TILES_X + x }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    /// Our own ink is new here.
    Ink,
    /// The app draws here: its picture is sent as it is.
    App,
}

/// One send to make.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Run { pub cells: Cells, pub ink: bool }
impl Run { pub fn rect(&self) -> Rect { self.cells.pixels(TILE) } }

pub struct Tiles {
    // A row fits in one bitset. Most pen passes have no ready tiles or
    // just a few near the tip, even on a page full of ink.
    ink: [u128; TILES_Y], app: [u128; TILES_Y], held_until: [f64; N],
    /// Sent fast from the app's own picture, and not drawn in quality since.
    fast: [bool; N],
    /// The app showed a new picture during the last fast send: greys the driver believes drawn may not be.
    doubt: [bool; N],
}
impl Default for Tiles { fn default() -> Self { Self::new() } }

impl Tiles {
    pub fn new() -> Tiles { Tiles { ink: [0; TILES_Y], app: [0; TILES_Y], held_until: [0.0; N], fast: [false; N], doubt: [false; N] } }
    pub fn mark(&mut self, r: Rect, m: Mark) { for (x, y) in Cells::of(r, TILE).iter() { self.mark_tile(x, y, m); } }
    pub fn mark_tile(&mut self, x: usize, y: usize, m: Mark) {
        let row = match m { Mark::Ink => &mut self.ink[y], Mark::App => &mut self.app[y] };
        *row |= 1 << x;
    }
    pub fn forget_app(&mut self) { self.app.fill(0); }

    /// What may go now. `app` includes the app's tiles, `deep` lets rows below join a run (a shape's long edge is then one send).
    pub fn due(&self, t: f64, app: bool, deep: bool) -> Vec<Run> {
        let marks = |y: usize| self.ink[y] | if app { self.app[y] } else { 0 };
        let wanted = |x: usize, y: usize| marks(y) & (1 << x) != 0;
        let free = |x: usize, y: usize| self.held_until[i(x, y)] <= t;
        let has_ink = |x: usize, y: usize| self.ink[y] & (1 << x) != 0;
        let inked = |c: Cells| c.iter().any(|(x, y)| has_ink(x,y));
        let mut count = 0;
        let mut bounds: Option<Cells> = None;
        for y in 0..TILES_Y {
            let mut row = marks(y);
            while row != 0 {
                let x = row.trailing_zeros() as usize;
                row &= row - 1;
                if !free(x,y) { continue; }
                count += 1;
                let cell = Cells::one(x,y);
                bounds = Some(bounds.map_or(cell, |b| b.join(cell)));
            }
        }
        let Some(all) = bounds else { return vec![] };
        // One update for everything where that wastes little and covers no tile still held.
        if all.count() <= count * 2 && all.iter().all(|(x, y)| free(x, y)) { return vec![Run { cells: all, ink: inked(all) }]; }
        let mut taken = [false; N];
        let mut runs = vec![];
        for y in all.t..=all.b {
            let mut x = all.l;
            while x <= all.r {
                let ok = |x: usize, y: usize, taken: &[bool; N]| wanted(x, y) && free(x, y) && !taken[i(x, y)];
                if !ok(x, y, &taken) { x += 1; continue; }
                let mut c = Cells::one(x, y);
                while c.r < all.r && ok(c.r + 1, y, &taken) { c.r += 1; }
                let ink = inked(c);
                while deep && !ink && c.b < all.b && (c.l..=c.r).all(|x| ok(x, c.b + 1, &taken) && !has_ink(x, c.b + 1)) { c.b += 1; }
                for (x, y) in c.iter() { taken[i(x, y)] = true; }
                x = c.r + 1;
                runs.push(Run { cells: c, ink });
            }
        }
        runs
    }
    /// A run was taken by the driver. `fast`: it was the app's picture in black and white; `swapped`: or a newer one as it was.
    pub fn sent(&mut self, run: &Run, until: f64, fast: bool, swapped: bool) {
        for (x, y) in run.cells.iter() { let k = i(x, y); self.ink[y] &= !(1 << x); self.app[y] &= !(1 << x); self.held_until[k] = until; self.fast[k] |= fast; if fast { self.doubt[k] = swapped; } }
    }

    /// The box round the tiles in doubt, which are so no longer: they go once more in black and white before any greys.
    pub fn take_doubt(&mut self) -> Option<Rect> {
        let round = (0..N).filter(|k| std::mem::take(&mut self.doubt[*k])).map(|k| Cells::one(k % TILES_X, k / TILES_X)).reduce(Cells::join);
        round.map(|c| c.pixels(TILE))
    }
    pub fn any_fast(&self) -> bool { self.fast.contains(&true) }
    pub fn is_fast(&self, x: u32, y: u32) -> bool { self.fast[i((x / TILE) as usize, (y / TILE) as usize)] }
    pub fn fast_boxes(&self) -> Vec<Cells> { group(|x, y| self.fast[i(x, y)], TILES_X, TILES_Y, 2, 64) }
    pub fn redrawn(&mut self, c: Cells) { for (x, y) in c.iter() { self.fast[i(x, y)] = false; } }
    /// A quality update went over the whole of these tiles.
    pub fn forget_fast(&mut self) { self.fast = [false; N]; }
    /// Makes the fast tiles of a box white, and nothing else.
    pub fn whiten(&self, at: Rect, p: &mut crate::Picture) {
        for c in Cells::of(at, TILE).iter().filter(|c| self.fast[i(c.0, c.1)]) {
            let Some(r) = common(Cells::one(c.0, c.1).pixels(TILE), at) else { continue };
            for y in r.y..r.y + r.h { p.row_mut(r.x, y, r.w).fill(255); }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn at(x: u32, y: u32) -> Rect { Rect { x: x * TILE, y: y * TILE, w: TILE, h: TILE } }

    #[test]
    fn near_tiles_go_as_one_far_ones_apart() {
        let mut t = Tiles::new();
        t.mark(at(3, 3), Mark::Ink); t.mark(at(4, 4), Mark::App);
        assert_eq!(t.due(1.0, true, true), vec![Run { cells: Cells { l: 3, t: 3, r: 4, b: 4 }, ink: true }]);
        assert_eq!(t.due(1.0, false, true), vec![Run { cells: Cells::one(3, 3), ink: true }]);
        t.mark(at(60, 40), Mark::App);
        assert_eq!(t.due(1.0, true, true).len(), 3);
    }
    #[test]
    fn a_held_tile_waits_and_nothing_is_sent_over_it() {
        let mut t = Tiles::new();
        t.mark(at(5, 5), Mark::App);
        let run = t.due(1.0, true, true)[0];
        t.sent(&run, 1.012, true, false);
        t.mark(at(4, 5), Mark::App); t.mark(at(5, 5), Mark::App); t.mark(at(6, 5), Mark::App);
        let runs = t.due(1.005, true, true);
        assert!(runs.len() == 2 && runs.iter().all(|r| !r.cells.near(Cells::one(5, 5), 0)));
        assert_eq!(t.due(1.012, true, true).len(), 1);
    }
    #[test]
    fn a_long_edge_is_one_send() {
        let mut t = Tiles::new();
        for y in 2..40 { t.mark(at(3, y), Mark::App); }
        for x in 3..60 { t.mark(at(x, 2), Mark::App); }
        assert_eq!(t.due(1.0, true, true).len(), 2);
        assert!(t.due(1.0, true, false).len() > 30);
    }
    #[test]
    fn every_mark_is_in_exactly_one_run() {
        let mut seed = 3u64;
        for _ in 0..400 {
            let mut t = Tiles::new();
            let mut n = [[0u8; TILES_X]; TILES_Y];
            for _ in 0..60 { seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407); let (x, y) = ((seed >> 40) as usize % 20, (seed >> 50) as usize % 20); t.mark(at(x as u32, y as u32), if seed >> 63 == 0 { Mark::Ink } else { Mark::App }); n[y][x] = 9; }
            for r in t.due(1.0, true, true) { for (x, y) in r.cells.iter() { if n[y][x] > 0 { n[y][x] -= 8; } } }
            assert!(n.iter().flatten().all(|k| *k <= 1), "missed or twice");
        }
    }
    #[test]
    fn marks_on_both_sides_of_bit_64_and_on_the_clipped_edge_survive() {
        let mut tiles = Tiles::new();
        tiles.mark_tile(63, 2, Mark::App);
        tiles.mark_tile(64, 2, Mark::Ink);
        tiles.mark_tile(TILES_X-1, TILES_Y-1, Mark::App);
        let runs = tiles.due(1.0, true, true);
        assert_eq!(runs.len(), 2);
        assert_eq!(runs[0].cells, Cells { l:63, r:64, t:2, b:2 });
        assert!(runs[0].ink);
        tiles.sent(&runs[0], 1.1, false, false);
        assert_eq!(tiles.due(1.0,true,true), vec![runs[1]]);
        tiles.mark_tile(64,2,Mark::Ink);
        tiles.forget_app();
        assert!(tiles.due(1.0,true,true).is_empty());
        assert_eq!(tiles.due(1.1,false,false)[0].cells, Cells::one(64,2));
    }

    #[test]
    fn whitening_keeps_to_the_marked_tiles() {
        let mut t = Tiles::new();
        t.mark(at(1, 1), Mark::App);
        let run = t.due(1.0, true, true)[0]; t.sent(&run, 1.0, true, false);
        let mut px = vec![7u8; crate::W as usize * 4 * crate::H as usize];
        let mut p = crate::Picture::new(&mut px, crate::W as usize * 4);
        t.whiten(Rect { x: 40, y: 20, w: 100, h: 100 }, &mut p);
        for y in 0..150 { for x in 0..150 { assert_eq!(p.luma(x, y) == 255, (40..64).contains(&x) && (32..64).contains(&y), "{x},{y}"); } }
    }
}

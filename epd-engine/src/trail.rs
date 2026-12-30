// SPDX-License-Identifier: AGPL-3.0-only
//! The tiles the pen passed, waiting for the app's ink. An app may show it at once or half a second later, in bursts, some
//! pixels beside the pen; so each of these tiles is looked at with every new picture, and goes when it looks different.
use crate::{area::{Cells, TILE, TILES_X, TILES_Y}, host::{BufferId, Host}};
use crate::{Picture, Rect};

/// Ink that has not come by then is left to the clean-up.
pub const WAIT_S: f64 = 1.0;

const BLANK: u64 = 0;
/// Stands for a tile's picture in the 16 levels the driver tells apart; `BLANK` if all of it is white. `before`: what stands for
/// the rows above.
fn look(p: &Picture, at: Rect, before: u64) -> u64 {
    (at.y..at.y + at.h).flat_map(|y| p.row(at.x, y, at.w).as_chunks::<4>().0).fold(before, |h, px| {
        let ink = 15 - (px[0] as u64 + 2 * px[1] as u64 + px[2] as u64) / 64;
        (h ^ ink).wrapping_mul(0x9e3779b97f4a7c15).rotate_left(23)
    })
}

/// A tile the pen passed, last at `t`.
struct Waiting {
    t: f64,
    /// The pen came here since the last look.
    new: bool,
    /// As last looked at. None: not known to be on the panel, so it goes with the next picture whatever it looks like.
    seen: Option<u64>,
    /// As last found in each of Android's buffers.
    held: Vec<(BufferId, u64)>,
}

/// All tiles of the panel, row by row; Some: waited for.
pub struct Trail {
    tiles: Vec<Option<Waiting>>,
    // The pen frequently moves within the same tile. Only brand new tiles
    // need a paper check. Keep their bounds until all reads succeed.
    arriving: Option<Cells>,
}
impl Default for Trail { fn default() -> Self { Self::new() } }
const fn i(x: usize, y: usize) -> usize { y * TILES_X + x }

impl Trail {
    pub fn new() -> Trail { Trail { tiles: (0..TILES_X * TILES_Y).map(|_| None).collect(), arriving: None } }
    pub fn clear(&mut self) { self.arriving = None; self.tiles.fill_with(|| None); }
    /// The tile is looked at with every picture.
    pub fn holds(&self, x: usize, y: usize) -> bool { self.tiles[i(x, y)].is_some() }
    /// The tile or one beside it is: an app's thick or smoothed line may reach there.
    pub fn is_near(&self, x: usize, y: usize) -> bool { Cells::one(x, y).grown(TILES_X, TILES_Y).iter().any(|(x, y)| self.holds(x, y)) }
    /// The pen drew in this box.
    pub fn passed(&mut self, r: Rect, t: f64) {
        for (x,y) in Cells::of(r,TILE).iter() {
            let tile = &mut self.tiles[i(x,y)];
            if let Some(w) = tile { w.t = t; continue; }
            let cell = Cells::one(x,y);
            self.arriving = Some(self.arriving.map_or(cell, |b| b.join(cell)));
            *tile = Some(Waiting { t, new:true, seen:None, held:vec![] });
        }
    }
    /// Remembers which of the tiles the pen just came to are blank: they need not go before something is there. What is in the
    /// others may be old, or a quick app's new ink.
    pub fn arrive(&mut self, host: &mut dyn Host) {
        let Some(at) = self.arriving else { return };
        if self.look_at(host, Some(at), |_, w, now| {
            w.new = false;
            w.seen = (now == BLANK).then_some(BLANK);
        }) { self.arriving = None; }
    }
    /// The app shows a new picture: the tiles that look different in it, and those beside them that the pen went on to. The
    /// next picture may come up during the send; the driver then copies that one, and its ink is there.
    pub fn changed(&mut self, t: f64, host: &mut dyn Host) -> Vec<(usize, usize)> {
        for w in &mut self.tiles { w.take_if(|w| t - w.t > WAIT_S); }
        let mut goes = vec![false; self.tiles.len()];
        let mut ink = vec![];
        self.look_at(host, None, |at, w, now| if w.seen.replace(now) != Some(now) { ink.push((at, w.t)); });
        for ((x, y), since) in ink {
            for (x, y) in Cells::one(x, y).grown(TILES_X, TILES_Y).iter() { goes[i(x, y)] |= self.tiles[i(x, y)].as_ref().is_some_and(|w| w.t >= since); }
        }
        (0..goes.len()).filter(|k| goes[*k]).map(|k| (k % TILES_X, k / TILES_X)).collect()
    }
    /// Did any of the tiles change in the buffer on the screen since it was last looked at? Android names a buffer first and draws
    /// into it then.
    pub fn redrawn(&mut self, host: &mut dyn Host) -> bool {
        let Some(buffer) = host.on_screen() else { return false };
        let mut any = false;
        // One row in four: a page full of strokes takes several ms to read, and this is done two or three times for each picture.
        self.rows_at(host, buffer, 4, |w, now| match w.held.iter_mut().find(|h| h.0 == buffer) {
            Some(h) => any |= std::mem::replace(&mut h.1, now) != now,
            None => { if w.held.len() > 3 { w.held.remove(0); } w.held.push((buffer, now)); }
        });
        any
    }
    /// What the panel got there is not known. False: the tile is not waited for.
    pub fn unsure(&mut self, x: usize, y: usize) -> bool { self.tiles[i(x, y)].as_mut().map(|w| w.seen = None).is_some() }

    /// As `look_at`, some rows of all the tiles.
    fn rows_at(&mut self, host: &mut dyn Host, buffer: BufferId, every: u32, mut then: impl FnMut(&mut Waiting, u64)) {
        for ty in 0..TILES_Y {
            let mut some: Vec<_> = self.tiles[i(0, ty)..i(0, ty) + TILES_X].iter_mut().enumerate().filter_map(|(x, w)| Some((x, w.as_mut()?, BLANK))).collect();
            for run in some.chunk_by_mut(|a, b| a.0 + 1 == b.0) {
                let at = Cells { l: run[0].0, t: ty, r: run[run.len() - 1].0, b: ty }.pixels(TILE);
                host.sample_rows(buffer, at, every, &mut |y, p| {
                    for (x, _, sum) in run.iter_mut() {
                        let c = Cells::one(*x, ty).pixels(TILE);
                        *sum = look(p, Rect { y, h: 1, ..c }, *sum);
                    }
                });
            }
            for (_, w, sum) in some { then(w, sum); }
        }
    }
    /// Tiles side by side are read in one go.
    fn look_at(&mut self, host: &mut dyn Host, arriving: Option<Cells>, mut then: impl FnMut((usize, usize), &mut Waiting, u64)) -> bool {
        let range = arriving.map_or(0..self.tiles.len(), |r| i(r.l,r.t)..i(r.r,r.b)+1);
        let start = range.start;
        let mut some: Vec<_> = self.tiles[range].iter_mut().enumerate().filter_map(|(j,w)| {
            let k = start+j;
            Some((k%TILES_X,k/TILES_X,w.as_mut().filter(|w| arriving.is_none() || w.new)?))
        }).collect();
        if some.is_empty() { return true; }
        let Some(buffer) = host.on_screen() else { return false };
        let mut complete = true;
        for run in some.chunk_by_mut(|a, b| (a.0 + 1, a.1) == (b.0, b.1)) {
            let at = Cells { l: run[0].0, t: run[0].1, r: run[run.len() - 1].0, b: run[0].1 }.pixels(TILE);
            complete &= host.read(buffer, at, &mut |p| for (x, y, w) in run.iter_mut() { let now = look(p, Cells::one(*x, *y).pixels(TILE), BLANK); then((*x, *y), w, now); });
        }
        complete
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::{BufferId, Event, PenNow, Why};
    use crate::{Request, H, W};

    struct Page(Vec<u8>, bool);
    impl Page {
        fn new() -> Page { Page(vec![255; (W * H * 4) as usize], true) }
        /// A little ink in a tile.
        fn ink(&mut self, x: u32, y: u32, shade: u8) { let mut p = Picture::new(&mut self.0, W as usize * 4); for i in 0..8 { p.set(x * TILE + 10 + i, y * TILE + 10, shade); } }
    }
    impl Host for Page {
        fn now(&self) -> f64 { 0.0 }
        fn pen_event(&mut self) -> Option<Event> { None }
        fn pen_now(&mut self) -> Option<PenNow> { None }
        fn on_screen(&mut self) -> Option<BufferId> { Some(0) }
        fn read(&mut self, _: BufferId, _: Rect, f: &mut dyn FnMut(&Picture)) -> bool {
            if !self.1 { return false; }
            f(&Picture::new(&mut self.0, W as usize * 4));
            true
        }
        fn edit(&mut self, _: BufferId, _: Rect, _: &mut dyn FnMut(&mut Picture)) -> bool { false }
        fn send(&mut self, _: Request, _: Why) -> bool { false }
    }
    /// The pen crosses tiles 2, 4, 6 ... of row 5, one every 0.1 s.
    fn crossed(page: &mut Page, tiles: usize) -> Trail {
        let mut t = Trail::new();
        for i in 0..tiles { t.passed(Cells::one(2 + 2 * i, 5).pixels(TILE), i as f64 / 10.0); }
        t.arrive(page);
        t
    }

    #[test]
    fn newly_visited_tiles_are_retried_after_a_failed_read() {
        let mut page = Page::new();
        let mut trail = Trail::new();
        trail.passed(Cells::one(1, 4).pixels(TILE), 0.0);
        page.1 = false;
        trail.arrive(&mut page);
        assert!(trail.arriving.is_some());
        page.1 = true;
        trail.passed(Cells::one(3, 5).pixels(TILE), 0.01);
        trail.arrive(&mut page);
        assert!(trail.arriving.is_none());
        assert!(trail.changed(0.02, &mut page).is_empty());
        page.ink(1, 4, 0);
        assert_eq!(trail.changed(0.03, &mut page), vec![(1, 4)]);
    }

    #[test]
    fn ink_goes_when_it_comes_and_once() {
        let mut p = Page::new();
        let mut t = crossed(&mut p, 5);
        assert_eq!(t.changed(0.5, &mut p), []);
        p.ink(2, 5, 30); p.ink(4, 5, 30);
        assert_eq!(t.changed(0.6, &mut p), [(2, 5), (4, 5)]);
        assert_eq!(t.changed(0.7, &mut p), []);
        p.ink(6, 5, 30);
        assert_eq!(t.changed(0.8, &mut p), [(6, 5)]);
    }
    #[test]
    fn ink_is_waited_for_a_second() {
        let mut p = Page::new();
        let mut t = crossed(&mut p, 2);
        p.ink(2, 5, 0); p.ink(4, 5, 0);
        assert_eq!(t.changed(1.05, &mut p), [(4, 5)]);
        assert!(!t.holds(2, 5) && t.holds(4, 5));
    }
    #[test]
    fn what_was_there_when_the_pen_came_goes_once() {
        let mut p = Page::new();
        p.ink(4, 5, 0);
        let mut t = crossed(&mut p, 3);
        assert_eq!(t.changed(0.3, &mut p), [(4, 5)]);
        assert_eq!(t.changed(0.4, &mut p), []);
        p.ink(4, 5, 255);   // rubbed out
        assert_eq!(t.changed(0.5, &mut p), [(4, 5)]);
    }
    #[test]
    fn the_tile_the_pen_went_on_to_goes_along() {
        let mut p = Page::new();
        let mut t = Trail::new();
        for x in 2..6 { t.passed(Cells::one(x, 5).pixels(TILE), x as f64 / 10.0); }
        t.arrive(&mut p);
        p.ink(3, 5, 0);
        assert_eq!(t.changed(0.6, &mut p), [(3, 5), (4, 5)]);
    }
    #[test]
    fn a_tile_the_panel_may_not_have_goes_again() {
        let mut p = Page::new();
        let mut t = crossed(&mut p, 2);
        p.ink(2, 5, 30);
        t.changed(0.2, &mut p);
        assert!(t.unsure(2, 5) && !t.unsure(3, 5));
        assert_eq!(t.changed(0.3, &mut p), [(2, 5)]);
    }
}

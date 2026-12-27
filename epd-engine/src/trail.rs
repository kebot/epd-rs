// SPDX-License-Identifier: AGPL-3.0-only
//! The tiles the pen passed, waiting for the app's ink. An app may show it at once or half a second later, in bursts, some
//! pixels beside the pen; so each of these tiles is looked at with every new picture, and goes when it looks different.
use crate::{area::{Cells, TILE, TILES_X, TILES_Y}, host::Host};
use epd_hal::{Picture, Rect};

/// Ink that has not come by then is left to the clean-up.
pub const WAIT_S: f64 = 1.0;

const BLANK: u64 = 0;
/// Stands for a tile's picture in the 16 levels the driver tells apart; `BLANK` if all of it is white.
fn look(p: &Picture, at: Rect) -> u64 {
    (at.y..at.y + at.h).flat_map(|y| p.row(at.x, y, at.w).as_chunks::<4>().0).fold(BLANK, |h, px| {
        let ink = 15 - (px[0] as u64 + 2 * px[1] as u64 + px[2] as u64) / 64;
        (h ^ ink).wrapping_mul(0x9e3779b97f4a7c15).rotate_left(23)
    })
}

struct Waiting {
    x: usize, y: usize,
    /// The pen came here since the last look.
    new: bool,
    /// As last looked at. None: not known to be on the panel, so it goes with the next picture whatever it looks like.
    seen: Option<u64>,
}

pub struct Trail { waiting: Vec<Waiting>, pen_at: Vec<f64> }
impl Default for Trail { fn default() -> Self { Self::new() } }

impl Trail {
    pub fn new() -> Trail { Trail { waiting: vec![], pen_at: vec![f64::MIN; TILES_X * TILES_Y] } }
    pub fn clear(&mut self) { self.waiting.clear(); }
    /// The tile is looked at with every picture.
    pub fn holds(&self, x: usize, y: usize) -> bool { self.waiting.iter().any(|w| (w.x, w.y) == (x, y)) }
    /// The pen drew in this box.
    pub fn passed(&mut self, r: Rect, t: f64) {
        for (x, y) in Cells::of(r, TILE).iter() {
            if !self.holds(x, y) { self.waiting.push(Waiting { x, y, new: true, seen: None }); }
            self.pen_at[y * TILES_X + x] = t;
        }
    }
    /// Remembers which of the tiles the pen just came to are blank: they need not go before something is there. What is in the
    /// others may be old, or a quick app's new ink.
    pub fn arrive(&mut self, host: &mut dyn Host) {
        look_at(&mut self.waiting, host, |w| w.new, |w, now| { w.new = false; w.seen = (now == BLANK).then_some(BLANK); });
    }
    /// The app shows a new picture: the tiles that look different in it, and those beside them that the pen went on to. The
    /// next picture may come up during the send; the driver then copies that one, and its ink is there.
    pub fn changed(&mut self, t: f64, host: &mut dyn Host) -> Vec<(usize, usize)> {
        let pen_at = |x: usize, y: usize| self.pen_at[y * TILES_X + x];
        self.waiting.retain(|w| t - pen_at(w.x, w.y) <= WAIT_S);
        let mut ink = vec![];
        look_at(&mut self.waiting, host, |_| true, |w, now| if w.seen.replace(now) != Some(now) { ink.push((w.x, w.y)); });
        let goes = |w: &&Waiting| ink.iter().any(|&(x, y)| Cells::one(x, y).near(Cells::one(w.x, w.y), 1) && pen_at(w.x, w.y) >= pen_at(x, y));
        self.waiting.iter().filter(goes).map(|w| (w.x, w.y)).collect()
    }
    /// What the panel got there is not known. False: the tile is not waited for.
    pub fn unsure(&mut self, x: usize, y: usize) -> bool { self.waiting.iter_mut().find(|w| (w.x, w.y) == (x, y)).map(|w| w.seen = None).is_some() }
}
/// One read for each row of tiles: the tablet brings whole rows of pixels in step before a look.
fn look_at(waiting: &mut [Waiting], host: &mut dyn Host, which: impl Fn(&Waiting) -> bool, mut then: impl FnMut(&mut Waiting, u64)) {
    let mut some: Vec<&mut Waiting> = waiting.iter_mut().filter(|w| which(w)).collect();
    if some.is_empty() { return; }
    let Some(buffer) = host.on_screen() else { return };
    some.sort_by_key(|w| (w.y, w.x));
    for row in some.chunk_by_mut(|a, b| a.y == b.y) {
        let at = Cells { l: row[0].x, t: row[0].y, r: row[row.len() - 1].x, b: row[0].y }.pixels(TILE);
        host.read(buffer, at, &mut |p| for w in row.iter_mut() { let now = look(p, Cells::one(w.x, w.y).pixels(TILE)); then(w, now); });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::{BufferId, Event, PenNow, Why};
    use epd_hal::{Request, H, W};

    struct Page(Vec<u8>);
    impl Page {
        fn new() -> Page { Page(vec![255; (W * H * 4) as usize]) }
        /// A little ink in a tile.
        fn ink(&mut self, x: u32, y: u32, shade: u8) { let mut p = Picture::new(&mut self.0, W as usize * 4); for i in 0..8 { p.set(x * TILE + 10 + i, y * TILE + 10, shade); } }
    }
    impl Host for Page {
        fn now(&self) -> f64 { 0.0 }
        fn pen_event(&mut self) -> Option<Event> { None }
        fn pen_now(&mut self) -> Option<PenNow> { None }
        fn on_screen(&mut self) -> Option<BufferId> { Some(0) }
        fn read(&mut self, _: BufferId, _: Rect, f: &mut dyn FnMut(&Picture)) -> bool { f(&Picture::new(&mut self.0, W as usize * 4)); true }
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

// SPDX-License-Identifier: AGPL-3.0-only
//! A pen in an app that draws its own ink: where the pen passed, each new picture's ink is sent at once (`trail`), and the rest
//! of the screen is looked at now and then for what the app draws elsewhere (a shape's far corner, a panel).
use crate::{area::{around, Cells, Region, BLOCK, BLOCKS_X, BLOCKS_Y, TILE}, host::Host, ink::{Point, SUB}, tiles::{Mark, Tiles}, trail::{Trail, WAIT_S}, watch::{Changed, Watch}};
use crate::{Rect, H, W};

/// A trail's margin: apps draw a little behind and beside the pen.
const PAD: i32 = 20;
/// Between two looks at the whole screen: while something changes away from the pen, and else.
const LOOK_AWAY_S: f64 = 0.10; const LOOK_S: f64 = 0.30;
/// The app's tiles are tried this long after the picture that brought them.
const FRESH_S: f64 = 0.25;
/// With the pen up, every so many rows of blocks are looked at for a page the pen opened. It changes at least so many of these
/// rows, in at least so many blocks away from the trail: a shape's edges cross a row in a few blocks only.
const PAGE_EVERY: usize = 16; const PAGE_ROWS: usize = 3; const PAGE_BLOCKS: usize = 16;
/// An app that showed no picture for so long is done drawing.
const NO_MORE_S: f64 = 0.04;
/// A page follows the pen only once it has gone a little way.
const MOVE_PX: i32 = 48;

/// The whole page moves: the pen has gone a way, and a large part of the screen changed, thickly.
fn scrolls(moved: (i32, i32), round: Rect, blocks: usize) -> bool {
    moved.0.abs().max(moved.1.abs()) >= MOVE_PX && round.w as u64 * round.h as u64 > W as u64 * H as u64 / 5 && blocks > BLOCKS_X * BLOCKS_Y / 25
}

/// The tile a block is in.
fn tile_of(x: usize, y: usize) -> (usize, usize) { let n = (TILE / BLOCK) as usize; (x / n, y / n) }

/// A look at the whole screen, in parts: in one go it held the pen up 37 ms. One part goes with each picture.
struct Look { part: usize, parts: usize, found: Changed }

pub struct Follow {
    trail: Trail,
    last_point: Option<f64>, picture_at: Option<f64>,
    look: Option<Look>, looked_at: f64, away: bool,
    /// The last look.
    began: f64,
    /// This stroke moved the page or opened another: not ours.
    not_ink: bool,
    pub strokes: i64, pub pictures: i64, pub scrolls: i64, pub aways: i64,
}
impl Default for Follow { fn default() -> Self { Self::new() } }

impl Follow {
    pub fn new() -> Follow {
        Follow { trail: Trail::new(), last_point: None, picture_at: None, look: None, looked_at: 0.0, away: false, began: 0.0, not_ink: false, strokes: 0, pictures: 0, scrolls: 0, aways: 0 }
    }
    pub fn land(&mut self) { self.not_ink = false; }
    /// The pen moved, `landed` the time this stroke began.
    pub fn point(&mut self, from: Point, to: Point, t: f64, landed: f64) {
        if self.not_ink { return; }
        if self.last_point.is_none_or(|l| l < landed) { self.strokes += 1; }
        self.last_point = Some(t);
        let Some(r) = around((from.0 / SUB, from.1 / SUB), (to.0 / SUB, to.1 / SUB), PAD) else { return };
        self.trail.passed(r, t);
    }
    /// The pen is drawing, or was a moment ago, or its ink still comes.
    pub fn live(&self, t: f64) -> bool { !self.not_ink && self.last_point.is_some_and(|l| t - l < if self.fresh(t) { WAIT_S } else { 0.3 }) }
    /// The pen's pace and waveform apply: to the last ink waited for, too, when it could not go at once.
    pub fn quick(&self, t: f64) -> bool { self.last_point.is_some_and(|l| t - l < WAIT_S + FRESH_S) }
    /// The app's tiles are to go as they come.
    pub fn fresh(&self, t: f64) -> bool { self.picture_at.is_some_and(|l| t - l < FRESH_S) }

    /// Another app is in front.
    pub fn leave(&mut self, tiles: &mut Tiles) { self.no_ink(tiles); (self.not_ink, self.last_point, self.picture_at) = (false, None, None); }
    /// The strokes so far are on the panel.
    pub fn forget(&mut self) { self.trail.clear(); }
    /// What the app shows now is no ink: nothing of it goes ahead of the rest.
    pub fn no_ink(&mut self, tiles: &mut Tiles) { self.not_ink = true; self.trail.clear(); self.look = None; tiles.forget_app(); }
    /// The whole screen was compared: a look begun before would find what is drawn already.
    pub fn compared(&mut self) { self.look = None; }
    /// With the pen up: is the new picture another page, a menu, a page that a finger moves? Those change much away from the trail.
    pub fn opens_page(&self, t: f64, host: &mut dyn Host, watch: &Watch) -> bool {
        if self.not_ink || self.last_point.is_none_or(|l| t - l > WAIT_S) { return false; }
        let Some(buffer) = host.on_screen() else { return false };
        let mut rows = 0;
        for by in (PAGE_EVERY / 2..BLOCKS_Y).step_by(PAGE_EVERY) {
            host.read(buffer, Watch::area(&(by..by + 1)), &mut |p| rows += (watch.differs(p, by).filter(|bx| { let (x, y) = tile_of(*bx, by); !self.trail.is_near(x, y) }).count() >= PAGE_BLOCKS) as usize);
        }
        rows >= PAGE_ROWS
    }
    /// See `Trail::redrawn`.
    pub fn redrawn(&mut self, host: &mut dyn Host) -> bool { self.trail.redrawn(host) }
    /// After the pen's points, before the next picture is looked at.
    pub fn arrive(&mut self, host: &mut dyn Host) { self.trail.arrive(host); }
    /// What a fast update left there is not known: it goes again.
    pub fn unsure(&mut self, at: Cells, tiles: &mut Tiles) { for (x, y) in at.iter() { if !self.trail.unsure(x, y) { tiles.mark_tile(x, y, Mark::App); } } }
    /// The app shows a new picture: its ink goes.
    pub fn picture(&mut self, t: f64, host: &mut dyn Host, tiles: &mut Tiles) {
        let ink = self.trail.changed(t, host);
        if ink.is_empty() { return; }
        for (x, y) in ink { tiles.mark_tile(x, y, Mark::App); }
        self.pictures += 1;
        self.picture_at = Some(t);
    }
    /// Looks at the next part of the screen, if it is time: with each new picture, and with each turn once the pen is up
    /// (`moved` is None) and none came for a moment. `shown`: when the last one came. What changed goes into `owed` for the
    /// clean-up, and into the tiles.
    #[allow(clippy::too_many_arguments)]   // the engine's parts it changes, each borrowed on its own
    pub fn look(&mut self, t: f64, shown: f64, moved: Option<(i32, i32)>, host: &mut dyn Host, watch: &mut Watch, tiles: &mut Tiles, owed: &mut Region) {
        if !self.live(t) { self.look = None; return; }
        if shown < t && (moved.is_some() || t - shown < NO_MORE_S) { return; }
        self.look.take_if(|_| t - self.looked_at > 0.5);   // begun long ago: the clean-up knows what it found already
        let mut look = match self.look.take() {
            Some(l) => l,
            None if shown <= self.began || t - self.looked_at < if self.away { LOOK_AWAY_S } else { LOOK_S } => return,
            None => { self.began = t; Look { part: 0, parts: if self.away { 2 } else { 6 }, found: Changed::default() } }
        };
        let rows = BLOCKS_Y * look.part / look.parts..BLOCKS_Y * (look.part + 1) / look.parts;
        let Some(buffer) = host.on_screen() else { return };
        host.read(buffer, Watch::area(&rows), &mut |p| if let Some(r) = watch.compare(p, rows.clone(), &mut look.found) { owed.add(r) });
        self.looked_at = host.now();
        look.part += 1;
        if look.part < look.parts { self.look = Some(look); return; }
        self.away = false;
        let Some(round) = look.found.round else { return };
        let mut beside = Changed::default();   // ink all over a page is no scroll
        for (x, y) in round.iter().filter(|c| look.found.has(c.0, c.1)) { let (tx, ty) = tile_of(x, y); if !self.trail.is_near(tx, ty) { beside.add(x, y); } }
        if beside.round.is_some_and(|r| scrolls(moved.unwrap_or_default(), r.pixels(BLOCK), beside.count)) { self.scrolls += 1; self.no_ink(tiles); return; }
        for (x, y) in round.iter().filter(|c| look.found.has(c.0, c.1)) {
            let (tx, ty) = tile_of(x, y);
            if self.trail.holds(tx, ty) { continue; }
            tiles.mark_tile(tx, ty, Mark::App);
            self.away = true;
        }
        if self.away { self.aways += 1; self.picture_at = Some(t); }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_thin_long_line_is_no_scroll_a_moving_page_is() {
        let half = Rect { x: 0, y: 0, w: W, h: H / 2 };
        assert!(scrolls((0, 60), half, 5000) && !scrolls((0, 60), half, 900) && !scrolls((10, 10), half, 5000));
        assert!(!scrolls((0, 60), Rect { h: H / 6, ..half }, 5000));
    }
}

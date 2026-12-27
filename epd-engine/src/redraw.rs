// SPDX-License-Identifier: AGPL-3.0-only
//! Strokes sent fast are black and white on the glass, and the driver believes their greys are drawn. Once the pen has been away
//! a while they are made white, and drawn again in quality: only their boxes, without a flash of the whole panel.
use crate::{area::TILE, host::{send_prepared, Host, Sent, Why}, tiles::Tiles};
use epd_hal::{Rect, Request};

/// The white has gone out by then.
const WHITE_S: f64 = 0.22;

#[derive(Default)]
pub struct Redraw {
    /// White on the glass, their greys still to come.
    owed: Vec<Rect>, white_at: f64,
    pub boxes: i64, pub swaps: i64,
}

/// What a step did.
pub enum Done { /** In quality; done with. */ Greys(Rect), /** An app's new picture ran into it: what the driver holds there is not known. */ Swapped(Rect) }

/// What the strokes wait for.
pub struct Quiet { pub since_pen: f64, pub since_picture: f64, pub pen_down: bool, pub finger: bool,
    /// All of the screen's changes are drawn. The white boxes take the tiles between the strokes along: a change still to be
    /// drawn there would go out fast, its greys lost.
    pub drawn: bool }
impl Quiet {
    fn enough(&self, wait_ms: i32) -> bool { wait_ms > 0 && !self.pen_down && !self.finger && self.drawn && self.since_pen >= wait_ms as f64 / 1000.0 && self.since_picture >= 0.3 }
}

impl Redraw {
    /// Another screen is up. Returns the boxes that are white on the glass and get no greys from here any more.
    pub fn forget(&mut self, tiles: &mut Tiles) -> Vec<Rect> { tiles.forget_fast(); std::mem::take(&mut self.owed) }
    /// The next step, if one is due.
    pub fn step(&mut self, t: f64, quiet: Quiet, wait_ms: i32, host: &mut dyn Host, tiles: &mut Tiles) -> Vec<Done> {
        let mut did = vec![];
        if !self.owed.is_empty() {   // whatever the pen does meanwhile: the strokes are not on the glass
            if t - self.white_at >= WHITE_S { while let Some(r) = self.owed.last() { if !host.send(Request::quality(*r), Why::Greys) { break; } did.push(Done::Greys(*r)); self.owed.pop(); } }
            return did;
        }
        if !tiles.any_fast() || !quiet.enough(wait_ms) { return vec![]; }
        for c in tiles.fast_boxes() {
            let at = c.pixels(TILE);
            match send_prepared(host, Request::fast(at), Why::White, &mut |p| tiles.whiten(at, p)) {
                Sent::Taken => { self.owed.push(at); self.white_at = host.now(); self.boxes += 1; tiles.redrawn(c); }
                Sent::Swapped => { self.swaps += 1; did.push(Done::Swapped(at)); }
                Sent::Refused => {}
            }
        }
        did
    }
}

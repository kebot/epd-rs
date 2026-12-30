// SPDX-License-Identifier: AGPL-3.0-only
//! Everything the engine needs from outside. The tablet has one (the daemon), the simulator another.
use crate::{Picture, Rect, Request};

/// Why an update was sent: for logs, statistics and the simulator's `explain`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// Under the pen.
    Pen,
    /// Strokes turned white, to be drawn again.
    White,
    /// The same strokes, drawn in all their greys.
    Greys,
    /// The page once it is still, in all greys.
    Settle,
    /// While the page moves, or keys are typed.
    Live,
    /// The whole panel, every pixel driven.
    Clean,
    /// An app asked for it.
    Asked,
    /// The sleep picture.
    Sleep,
}
impl Why {
    pub const ALL: [Why; 8] = [Why::Pen, Why::White, Why::Greys, Why::Settle, Why::Live, Why::Clean, Why::Asked, Why::Sleep];
    /// Its name in logs and statistics.
    pub fn name(self) -> &'static str {
        match self { Why::Pen => "pen", Why::White => "white", Why::Greys => "greys", Why::Settle => "settle", Why::Live => "live", Why::Clean => "clean", Why::Asked => "asked", Why::Sleep => "sleep" }
    }
}

/// One event of the pen, as the kernel gives it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Event { pub t: f64, pub kind: u16, pub code: u16, pub value: i32 }

/// Where the pen is, asked for outright.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PenNow { pub x: i32, pub y: i32, pub pressure: i32, pub near: bool, pub down: bool }

/// Names one of the buffers Android takes turns with.
pub type BufferId = u32;

pub trait Host {
    /// Seconds.
    fn now(&self) -> f64;
    fn pen_event(&mut self) -> Option<Event>;
    /// None if the kernel would not say.
    fn pen_now(&mut self) -> Option<PenNow>;
    fn touch_event(&mut self) -> Option<Event> { None }
    /// Frames the panel has driven since the start.
    fn frames(&mut self) -> Option<i64> { None }
    /// Degrees.
    fn battery_celsius(&mut self) -> i32 { 25 }
    /// Every buffer held: with the display off nobody says which one the driver takes.
    fn buffers(&mut self) -> Vec<BufferId> { self.on_screen().into_iter().collect() }
    /// One grey byte a pixel, as the panel lies.
    fn sleep_picture(&mut self) -> Option<Vec<u8>> { None }
    /// The buffer the screen shows now: the one the driver would copy.
    fn on_screen(&mut self) -> Option<BufferId>;
    /// Does nothing for so many seconds.
    fn idle(&mut self, _seconds: f64) {}
    /// Looks at a box of a buffer. False if that buffer is gone.
    fn read(&mut self, buffer: BufferId, at: Rect, f: &mut dyn FnMut(&Picture)) -> bool;
    /// Sample every nth row. A mapped display can synchronize the sampled
    /// cache lines together. The callback reads only the given row.
    fn sample_rows(&mut self, buffer: BufferId, at: Rect, every: u32, f: &mut dyn FnMut(u32, &Picture)) {
        for y in (at.y..at.y + at.h).step_by(every as usize) {
            self.read(buffer, Rect { y, h: 1, ..at }, &mut |p| f(y, p));
        }
    }
    /// Changes a box of a buffer; what was written reaches the driver.
    fn edit(&mut self, buffer: BufferId, at: Rect, f: &mut dyn FnMut(&mut Picture)) -> bool;
    /// Sends one update. False if the driver refused it.
    fn send(&mut self, request: Request, why: Why) -> bool;
}

/// What became of `send_prepared`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sent {
    Refused,
    Taken,
    /// Taken, but the app showed a new picture meanwhile: which of the two the driver copied is not known.
    Swapped,
}

/// Stands in the unused fourth byte of a pixel we changed. Android writes 255 there: a pixel without it is Android's own again.
const OURS: u8 = 0x5a;

/// So many rows are changed in one go. The change reaches the buffer only at the end, over whatever Android drew meanwhile, so
/// it has to be quick.
const ROWS: u32 = 16;

/// Changes a box of a buffer a few rows at a time, while the screen shows it: once its picture is there, Android draws no more
/// into that one.
/// False: the screen went on to another, and the rest was left alone.
pub fn change_shown(host: &mut dyn Host, buffer: BufferId, at: Rect, f: &mut dyn FnMut(Rect, &mut Picture)) -> bool {
    pieces(at, ROWS).all(|piece| host.on_screen() == Some(buffer) && host.edit(buffer, piece, &mut |p| f(piece, p)))
}
fn pieces(at: Rect, rows: u32) -> impl Iterator<Item = Rect> { (at.y..at.y + at.h).step_by(rows as usize).map(move |y| Rect { y, h: rows.min(at.y + at.h - y), ..at }) }

/// A box as it was, for `undo`; how many of its pixels were changed, and whether all of it was gone through.
pub struct Kept { pixels: Vec<u8>, ours: usize, whole: bool }
impl Kept {
    fn new(at: Rect) -> Kept { Kept { pixels: Vec::with_capacity((at.w * at.h) as usize * 4), ours: 0, whole: true } }
    /// Changes a box, remembers what was there and marks what is ours.
    fn change(&mut self, at: Rect, p: &mut Picture, prepare: &mut dyn FnMut(Rect, &mut Picture)) {
        let from = self.pixels.len();
        for y in at.y..at.y + at.h { self.pixels.extend_from_slice(p.row(at.x, y, at.w)); }
        prepare(at, p);
        for (y, old) in (at.y..).zip(self.pixels[from..].chunks_exact(at.w as usize * 4)) {
            for (px, old) in p.row_mut(at.x, y, at.w).as_chunks_mut::<4>().0.iter_mut().zip(old.as_chunks::<4>().0) { if px[..3] != old[..3] { px[3] = OURS; self.ours += 1; } }
        }
    }
}

/// Changes a box of a buffer with the display off, when nobody says which one the screen would show: a row at a time, for
/// Android may be waking up and drawing. None if the buffer is gone.
pub fn change(host: &mut dyn Host, buffer: BufferId, at: Rect, prepare: &mut dyn FnMut(Rect, &mut Picture)) -> Option<Kept> {
    let mut kept = Kept::new(at);
    pieces(at, 1).all(|piece| host.edit(buffer, piece, &mut |p| kept.change(piece, p, prepare))).then_some(kept)
}
/// Puts the app's picture back, but only where ours still stands: Android may have drawn its next picture into this buffer
/// meanwhile, and the old one over it would stay on the glass, unseen in any screenshot. A row at a time, for it may be
/// drawing now. False if it had, or if not all of the box was ours.
pub fn undo(host: &mut dyn Host, buffer: BufferId, at: Rect, kept: &Kept) -> bool {
    let (mut untouched, mut back) = (kept.whole, 0);
    for (y, old) in (at.y..).zip(kept.pixels.chunks_exact(at.w as usize * 4)) {
        host.edit(buffer, Rect { y, h: 1, ..at }, &mut |p| {
            for (px, old) in p.row_mut(at.x, y, at.w).as_chunks_mut::<4>().0.iter_mut().zip(old.as_chunks::<4>().0) { if px[3] == OURS { *px = *old; back += 1; } else if px != old { untouched = false; } }
        });
    }
    untouched && back == kept.ours   // the same shade drawn again is a new picture too
}

/// Sends a box as `prepare` changes it, and puts the app's picture back at once.
pub fn send_prepared(host: &mut dyn Host, request: Request, why: Why, prepare: &mut dyn FnMut(Rect, &mut Picture)) -> Sent {
    let Some(buffer) = host.on_screen() else { return Sent::Refused };
    let mut kept = Kept::new(request.at);
    kept.whole = change_shown(host, buffer, request.at, &mut |piece, p| kept.change(piece, p, prepare));
    let before = host.on_screen() == Some(buffer);
    let taken = host.send(request, why);
    let same = before && host.on_screen() == Some(buffer);
    match (taken, undo(host, buffer, request.at, &kept) && same) { (false, _) => Sent::Refused, (true, true) => Sent::Taken, (true, false) => Sent::Swapped }
}

#[cfg(test)]
mod tests {
    use super::*;
    /// Android draws its next picture into the very buffer the engine is changing, while the update is sent.
    struct Redrawn { px: Vec<u8>, next: Option<(Rect, u8)> }
    impl Host for Redrawn {
        fn now(&self) -> f64 { 0.0 }
        fn pen_event(&mut self) -> Option<Event> { None }
        fn pen_now(&mut self) -> Option<PenNow> { None }
        fn on_screen(&mut self) -> Option<BufferId> { Some(1) }
        fn read(&mut self, _: BufferId, _: Rect, f: &mut dyn FnMut(&Picture)) -> bool { f(&Picture::new(&mut self.px, crate::W as usize * 4)); true }
        fn edit(&mut self, _: BufferId, _: Rect, f: &mut dyn FnMut(&mut Picture)) -> bool { f(&mut Picture::new(&mut self.px, crate::W as usize * 4)); true }
        fn send(&mut self, _: Request, _: Why) -> bool {
            if let Some((r, v)) = self.next { self.edit(1, r, &mut |p| for y in r.y..r.y + r.h { for px in p.row_mut(r.x, y, r.w).as_chunks_mut::<4>().0 { *px = [v, v, v, 255]; } }); }
            true
        }
    }
    /// The owner, 2026-12-27: half a home screen on the glass after the Quick Panel, and a whole one in the screenshot.
    #[test]
    fn a_picture_drawn_meanwhile_is_not_painted_over() {
        let (at, half) = (Rect { x: 0, y: 0, w: 64, h: 64 }, Rect { x: 0, y: 0, w: 64, h: 32 });
        // the new picture's shade: another one, the one we had put there, the one that was there before
        for (next, sent) in [(None, Sent::Taken), (Some(40), Sent::Swapped), (Some(255), Sent::Swapped), (Some(200), Sent::Swapped)] {
            let mut h = Redrawn { px: [200, 200, 200, 255].repeat((crate::W * crate::H) as usize), next: next.map(|v| (half, v)) };
            let got = send_prepared(&mut h, Request::fast(at), Why::Live, &mut |r, p| for y in r.y..r.y + r.h { for x in 0..64 { p.set(x, y, 255); } });
            assert_eq!(got, sent, "{next:?}");
            let p = Picture::new(&mut h.px, crate::W as usize * 4);
            assert_eq!((p.row(5, 5, 1), p.luma(5, 50)), (&[next.unwrap_or(200), next.unwrap_or(200), next.unwrap_or(200), 255][..], 200), "{next:?}");
        }
    }
}

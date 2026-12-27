// SPDX-License-Identifier: AGPL-3.0-only
//! Everything the engine needs from outside. The tablet has one (the daemon), the simulator another.
use epd_hal::{Picture, Rect, Request};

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
    Sleep,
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
    fn battery(&mut self) -> i32 { 25 }
    /// Every buffer held: with the display off nobody says which one the driver takes.
    fn buffers(&mut self) -> Vec<BufferId> { self.on_screen().into_iter().collect() }
    /// One grey byte a pixel, as the panel lies.
    fn sleep_picture(&mut self) -> Option<Vec<u8>> { None }
    /// The buffer the screen shows now: the one the driver would copy.
    fn on_screen(&mut self) -> Option<BufferId>;
    /// Looks at a box of a buffer. False if that buffer is gone.
    fn read(&mut self, buffer: BufferId, at: Rect, f: &mut dyn FnMut(&Picture)) -> bool;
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

/// A box as it was, for `undo`, and how many of its pixels were changed.
pub struct Kept { pixels: Vec<u8>, ours: usize }

/// Changes a box for the driver's copy alone. None if the buffer is gone.
pub fn change(host: &mut dyn Host, buffer: BufferId, at: Rect, prepare: &mut dyn FnMut(&mut Picture)) -> Option<Kept> {
    let (mut kept, mut ours) = (vec![], 0);
    host.edit(buffer, at, &mut |p| {
        kept = p.copy(at);
        prepare(p);
        for (y, old) in (at.y..).zip(kept.chunks_exact(at.w as usize * 4)) {
            for (px, old) in p.row_mut(at.x, y, at.w).as_chunks_mut::<4>().0.iter_mut().zip(old.as_chunks::<4>().0) { if px[..3] != old[..3] { px[3] = OURS; ours += 1; } }
        }
    }).then_some(Kept { pixels: kept, ours })
}
/// Puts the app's picture back, but only where ours still stands: Android may have drawn its next picture into this buffer
/// meanwhile, and the old one over it would stay on the glass, unseen in any screenshot. False if it had.
pub fn undo(host: &mut dyn Host, buffer: BufferId, at: Rect, kept: &Kept) -> bool {
    let (mut untouched, mut back) = (true, 0);
    host.edit(buffer, at, &mut |p| {
        for (y, old) in (at.y..).zip(kept.pixels.chunks_exact(at.w as usize * 4)) {
            for (px, old) in p.row_mut(at.x, y, at.w).as_chunks_mut::<4>().0.iter_mut().zip(old.as_chunks::<4>().0) { if px[3] == OURS { *px = *old; back += 1; } else if px != old { untouched = false; } }
        }
    });
    untouched && back == kept.ours   // the same shade drawn again is a new picture too
}

/// Sends a box as `prepare` changes it, and puts the app's picture back at once.
pub fn send_prepared(host: &mut dyn Host, request: Request, why: Why, prepare: &mut dyn FnMut(&mut Picture)) -> Sent {
    let Some(buffer) = host.on_screen() else { return Sent::Refused };
    let Some(kept) = change(host, buffer, request.at, prepare) else { return Sent::Refused };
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
        fn read(&mut self, _: BufferId, _: Rect, f: &mut dyn FnMut(&Picture)) -> bool { f(&Picture::new(&mut self.px, epd_hal::W as usize * 4)); true }
        fn edit(&mut self, _: BufferId, _: Rect, f: &mut dyn FnMut(&mut Picture)) -> bool { f(&mut Picture::new(&mut self.px, epd_hal::W as usize * 4)); true }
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
            let mut h = Redrawn { px: [200, 200, 200, 255].repeat((epd_hal::W * epd_hal::H) as usize), next: next.map(|v| (half, v)) };
            let got = send_prepared(&mut h, Request::fast(at), Why::Live, &mut |p| for y in 0..64 { for x in 0..64 { p.set(x, y, 255); } });
            assert_eq!(got, sent, "{next:?}");
            let p = Picture::new(&mut h.px, epd_hal::W as usize * 4);
            assert_eq!((p.row(5, 5, 1), p.luma(5, 50)), (&[next.unwrap_or(200), next.unwrap_or(200), next.unwrap_or(200), 255][..], 200), "{next:?}");
        }
    }
}

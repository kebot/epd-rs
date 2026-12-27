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

/// Sends a box as `prepare` changes it, and puts the app's picture back at once: the change is for the driver's copy alone.
pub fn send_prepared(host: &mut dyn Host, request: Request, why: Why, prepare: &mut dyn FnMut(&mut Picture)) -> Sent {
    let Some(buffer) = host.on_screen() else { return Sent::Refused };
    let mut kept = vec![];
    if !host.edit(buffer, request.at, &mut |p| { kept = p.copy(request.at); prepare(p) }) { return Sent::Refused; }
    let taken = host.send(request, why);
    host.edit(buffer, request.at, &mut |p| p.put(request.at, &kept));
    match (taken, host.on_screen() == Some(buffer)) { (false, _) => Sent::Refused, (true, true) => Sent::Taken, (true, false) => Sent::Swapped }
}

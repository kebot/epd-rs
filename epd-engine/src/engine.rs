// SPDX-License-Identifier: AGPL-3.0-only
//! The engine: one `pass` for each turn of the daemon's loop.
use crate::{area::{around, Region, BLOCKS_Y}, follow::Follow, host::{send_prepared, Host, Sent, Why}, ink::{Brush, Ink, SUB}, pen::{Digitizer, Do, Pen}, redraw::{Quiet, Redraw}, tiles::{Mark, Tiles}, watch::{Changed, Watch}};
use epd_hal::{Picture, Rect, Request};

/// Settings, under the names epd.conf has.
#[derive(Clone, Debug)]
pub struct Config {
    /// How long a tile is held back after a send. The driver starts an update over one still being driven at once, so this is
    /// only the pace of the pictures (measured 2026-12-26).
    pub go103_flight_ms: i32,
    /// The least time between two rounds of pen sends.
    pub ink_min_ms: i32,
    /// Follow the pen in apps that draw their own ink.
    pub pen_eager: bool,
    /// Strokes are drawn again this long after the pen has gone; 0 = never.
    pub pen_idle_full_ms: i32,
    pub predict_ms: i32,
}
impl Default for Config { fn default() -> Self { Config { go103_flight_ms: 12, ink_min_ms: 11, pen_eager: true, pen_idle_full_ms: 1500, predict_ms: 12 } } }

/// Where the engine draws the ink itself.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pad { pub area: Rect, pub brush: Brush }
impl Pad {
    fn holds(&self, x: i32, y: i32) -> bool { let a = self.area; x >= a.x as i32 && y >= a.y as i32 && x < (a.x + a.w) as i32 && y < (a.y + a.h) as i32 }
}

/// What is in front of the user.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Front { pub app: String, pub pad: Option<Pad>, /** An app that draws its own ink, on a light page. */ pub follow_pen: bool, pub finger: bool }

pub struct Engine {
    pub config: Config, front: Front,
    pub pen: Pen, pub ink: Ink, pub tiles: Tiles, pub follow: Follow, pub redraw: Redraw, watch: Watch,
    /// To be drawn in quality once the page is still.
    owed: Region, picture_at: f64, settled_for: f64, sent_at: f64, strokes_in: String,
    /// This stroke is ours to draw; its first mark is still to come.
    inking: bool, first: bool,
}

/// Pure black and white: a fast waveform leaves a grey undrawn while the driver counts it as drawn.
fn black_white(at: Rect, p: &mut Picture) {
    for y in at.y..at.y + at.h {
        for px in p.row_mut(at.x, y, at.w).as_chunks_mut::<4>().0 { let v = if (px[0] as u16 + 2 * px[1] as u16 + px[2] as u16) / 4 < 0x90 { 0 } else { 255 }; px[..3].fill(v); }
    }
}

impl Engine {
    pub fn new(config: Config, digitizer: Digitizer) -> Engine {
        Engine { config, front: Front::default(), pen: Pen::new(digitizer), ink: Ink::new(), tiles: Tiles::new(), follow: Follow::new(), redraw: Redraw::default(), watch: Watch::new(), owed: Region::default(), picture_at: 0.0, settled_for: 0.0, sent_at: 0.0, strokes_in: String::new(), inking: false, first: false }
    }
    /// The picture on the screen counts as drawn.
    pub fn start(&mut self, host: &mut dyn Host) { if let Some(b) = host.on_screen() { host.read(b, Rect::ALL, &mut |p| { self.watch.compare(p, 0..BLOCKS_Y, &mut Changed::default()); }); } }
    pub fn front(&mut self, front: Front) { self.front = front; }

    /// One turn. `new_picture`: Android has shown another picture since the last one.
    pub fn pass(&mut self, host: &mut dyn Host, new_picture: bool) {
        let t = host.now();
        self.ink.lead_ms = self.config.predict_ms;
        self.read_pen(host, t);
        self.flush(host, t, self.follow.fresh(t));
        if new_picture {
            self.picture_at = t;
            if self.follows() {
                self.follow.picture(t, &mut self.tiles);
                self.flush(host, t, true);
                let moved = self.pen.began.zip(self.pen.at).filter(|_| self.pen.down).map_or((0, 0), |(a, b)| ((b.0 - a.0) / SUB, (b.1 - a.1) / SUB));
                self.follow.look(t, moved, host, &mut self.watch, &mut self.tiles, &mut self.owed);
            }
        }
        self.settle(host);
        if self.strokes_in != self.front.app { self.tiles.forget_fast(); }
        let t = host.now();
        let quiet = Quiet { since_pen: t - self.pen.seen_at, since_picture: t - self.picture_at, pen_down: self.pen.down, finger: self.front.finger };
        for r in self.redraw.step(t, quiet, self.config.pen_idle_full_ms, host, &mut self.tiles) { self.owed.add(r); self.picture_at = host.now(); }
    }

    fn follows(&self) -> bool { self.config.pen_eager && self.front.follow_pen }

    fn read_pen(&mut self, host: &mut dyn Host, t: f64) {
        if self.pen.gone(t) { self.inking = false; }
        let mut drew = false;
        while let Some(e) = host.pen_event() {
            match self.pen.event(e, t, || host.pen_now()) {
                Some(Do::Land) => { self.follow.land(); self.ink.new_stroke(); self.inking = false; self.first = true; }
                Some(Do::Lift) => { self.no_tail(); self.ink.new_stroke(); self.inking = false; self.flush(host, t, false); }
                Some(Do::Rub) => self.ink.clear(),
                Some(Do::Point { from, missed, at, t: when }) => {
                    self.inking |= self.front.pad.is_some_and(|p| p.holds(at.0 / SUB, at.1 / SUB));
                    if !self.inking {
                        if self.follows() { self.strokes_in.clone_from(&self.front.app); self.follow.point(from.or(missed).unwrap_or(at), at, host.now(), self.pen.down_at); }
                        continue;
                    }
                    let brush = self.front.pad.map(|p| p.brush).unwrap_or_default();
                    if self.pen.rubs() {   // the app takes ink away: its picture is sent there as it comes
                        if let Some(r) = from.and_then(|f| around((f.0 / SUB, f.1 / SUB), (at.0 / SUB, at.1 / SUB), brush.half_width + 12)) { self.tiles.mark(r, Mark::App); }
                    } else {
                        self.no_tail();
                        if let Some(r) = self.ink.line(from.unwrap_or(at), at, self.pen.pressure, &brush) { self.tiles.mark(r, Mark::Ink); }
                        self.ink.sample(at, when);
                    }
                    drew = true;
                    // The first mark does not wait for the rest of the batch: it is the one a person waits for.
                    let now = host.now();
                    if std::mem::take(&mut self.first) && self.flush(host, now, false) > 0 { drew = false; }
                }
                None => {}
            }
        }
        if !drew { return; }
        if self.pen.down && self.inking && !self.pen.rubs() {
            let pad = self.front.pad;
            if let Some(r) = self.ink.lead(|x, y| pad.is_some_and(|p| p.holds(x, y))) { self.tiles.mark(r, Mark::Ink); }   // never ahead out of the writing area
        }
        let now = host.now();
        self.flush(host, now, false);
    }
    fn no_tail(&mut self) { if let Some(r) = self.ink.take_back() { self.tiles.mark(r, Mark::Ink); } }

    /// Sends what is marked. `app`: the app's tiles too.
    fn flush(&mut self, host: &mut dyn Host, t: f64, app: bool) -> usize {
        if t - self.sent_at < self.config.ink_min_ms as f64 / 1000.0 { return 0; }
        let quick = app && self.follow.quick(t);
        let until = t + if quick || self.front.pad.is_some() { self.config.go103_flight_ms as f64 / 1000.0 } else { 0.137 };
        let mut sent = 0;
        for run in self.tiles.due(t, app, quick) {
            let request = Request::fast(run.rect());
            let taken = if run.ink { self.stamp(host, request.at); host.send(request, Why::Pen) }
                else if quick { send_prepared(host, request, Why::Pen, &mut |p| black_white(request.at, p)) != Sent::Refused }
                else { host.send(request, Why::Pen) };
            if !taken { continue; }
            self.tiles.sent(&run, until, quick && !run.ink);
            self.owed.add(request.at);
            self.sent_at = t;
            sent += 1;
        }
        sent
    }
    fn stamp(&mut self, host: &mut dyn Host, at: Rect) {
        let white = self.front.pad.is_some_and(|p| p.brush.white);
        let Some(buffer) = host.on_screen() else { return };
        if let Some(area) = self.ink.stamps(buffer, at) { host.edit(buffer, area, &mut |p| self.ink.stamp(buffer, at, white, p)); }
    }

    /// Once the page is still: one quality pass over everything that changed or went out in black and white.
    fn settle(&mut self, host: &mut dyn Host) {
        let t = host.now();
        let after_pen = if self.front.pad.is_some() { 1.0 } else { 0.35 };
        if self.settled_for == self.picture_at && self.owed.get().is_none() { return; }
        if self.pen.down || self.front.finger || t - self.picture_at < 0.6 || t - self.pen.up_at < after_pen { return; }
        if self.front.pad.is_some() { self.ink.clear(); }   // the app has drawn the strokes itself by now
        let Some(buffer) = host.on_screen() else { return };
        let (watch, owed) = (&mut self.watch, &mut self.owed);
        host.read(buffer, Rect::ALL, &mut |p| if let Some(r) = watch.compare(p, 0..BLOCKS_Y, &mut Changed::default()) { owed.add(r) });
        self.settled_for = self.picture_at;
        if let Some(r) = self.owed.get() { if host.send(Request::quality(r), Why::Settle) { self.owed.take(); } }
    }
}

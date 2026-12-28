// SPDX-License-Identifier: AGPL-3.0-only
//! The Rust engine (../epd-engine) in the simulated tablet.
use crate::{engine::{turns, unknown, Signal, World, COUNTERS}, panel::{Rect as Box, Why as Reason}};
use epd_engine::{engine::{Config, Engine, Front, Pad}, refresh::Style, host::{BufferId, Event, Host, PenNow, Why}, ink::Brush, pen::Digitizer};
use epd_hal::{Mode, Picture, Rect, Request, H, W};

/// Reading the whole picture on the tablet, seconds.
const READ_S: f64 = 0.037;
/// Changing the whole picture, or putting it back: turns with a fast update of 28 and 74 % of it took 109 and 169 ms.
const EDIT_S: f64 = 0.09;

impl Host for World {
    fn now(&self) -> f64 { self.now }
    fn pen_event(&mut self) -> Option<Event> { self.queue.pop_front().map(|(t, kind, code, value)| Event { t, kind, code, value }) }
    fn touch_event(&mut self) -> Option<Event> { self.touches.pop_front().map(|(t, kind, code, value)| Event { t, kind, code, value }) }
    fn frames(&mut self) -> Option<i64> { Some(self.panel.updates.iter().filter(|u| u.back + 0.09 < self.now).map(|u| u.frames as i64).sum()) }
    fn battery(&mut self) -> i32 { self.panel.celsius - epd_engine::timing::WARMER }
    fn buffers(&mut self) -> Vec<BufferId> { (0..self.buffers.len() as BufferId).collect() }
    /// Grey stripes: nothing a page looks like.
    fn sleep_picture(&mut self) -> Option<Vec<u8>> { Some((0..W * H).map(|i| if i / W / 100 % 2 == 0 { 0 } else { 136 }).collect()) }
    fn pen_now(&mut self) -> Option<PenNow> { Some(PenNow { x: self.abs[0], y: self.abs[1], pressure: self.abs[2], near: self.keys[0], down: self.keys[1] }) }
    fn on_screen(&mut self) -> Option<BufferId> { Some(self.front as BufferId) }
    fn idle(&mut self, seconds: f64) { self.advance(self.now + seconds); }
    fn read(&mut self, buffer: BufferId, at: Rect, f: &mut dyn FnMut(&Picture)) -> bool {
        f(&Picture::new(&mut self.buffers[buffer as usize].px, W as usize * 4));
        let (t, took) = (self.now, READ_S * (at.w * at.h) as f64 / (W * H) as f64);
        if took > 0.003 { self.looks.push((t, took)); }
        self.advance(t + took);
        true
    }
    /// As on the tablet: the change is made in the processor's cache and written out at the end, in whole lines of 64 bytes, over
    /// whatever Android drew into the buffer since it was read.
    fn edit(&mut self, buffer: BufferId, at: Rect, f: &mut dyn FnMut(&mut Picture)) -> bool {
        let (b, row) = (buffer as usize, W as usize * 4);
        let took = EDIT_S * (at.w * at.h) as f64 / (W * H) as f64;
        if at.w * 8 <= W { f(&mut Picture::new(&mut self.buffers[b].px, row)); return true; }   // a pen's small box: its time is part of the measured call
        // One row takes microseconds there. Here Android's picture comes all at once, and would always meet one of them.
        if at.h == 1 || self.next_event() > self.now + took { f(&mut Picture::new(&mut self.buffers[b].px, row)); self.advance(self.now + took); return true; }
        let read = self.buffers[b].px.clone();
        let mut cache = read.clone();
        f(&mut Picture::new(&mut cache, row));
        self.advance(self.now + took);
        for y in at.y as usize..(at.y + at.h) as usize {
            for l in (y * row + at.x as usize * 4 & !63..y * row + (at.x + at.w) as usize * 4).step_by(64) { if cache[l..l + 64] != read[l..l + 64] { self.buffers[b].px[l..l + 64].copy_from_slice(&cache[l..l + 64]); } }
        }
        true
    }
    fn send(&mut self, r: Request, why: Why) -> bool {
        let at = Box { x: r.at.x as usize, y: r.at.y as usize, w: r.at.w as usize, h: r.at.h as usize };
        self.update(at, r.wave as u8, r.mode == Mode::Full, match why { Why::Pen => Reason::Pen, Why::White => Reason::White, Why::Greys => Reason::Greys, Why::Settle => Reason::Settle, Why::Live => Reason::Live, Why::Clean => Reason::Clean, Why::Asked => Reason::Asked, Why::Sleep => Reason::Sleep })
    }
}

pub fn run(w: &mut World, conf: &[(String, i32)], end: f64, stops: &[f64], look: &mut dyn FnMut(&World)) -> Result<Vec<(&'static str, i64)>, String> {
    let mut c = Config::default();
    for (k, v) in conf { if !c.set(k, *v) { return Err(unknown(k)); } }
    let mut e = Engine::new(c, Digitizer { x: W as i32 - 1, y: H as i32 - 1 });
    let mut front = Front { app: "sim.app".into(), pad: w.notes.then(|| Pad { area: Rect::ALL, brush: Brush::default() }), follow_pen: !w.notes, ..Front::default() };
    e.front(front.clone());
    let t = w.now;
    e.start(w);
    w.now = t;   // the first picture was seen before the scene began
    // as on the tablet: a new picture is noticed by its buffer, and after three more the same buffer is back
    let (mut shown, mut active) = (w.front, w.now);
    turns(w, end, stops, look, &mut |w, _| {
        let new = std::mem::replace(&mut shown, w.front) != w.front;
        if new || !w.arrived.is_empty() || !w.queue.is_empty() || !w.touches.is_empty() { active = w.now; }
        while let Some(s) = w.arrived.pop_front() {
            match s {
                Signal::Touch(..) => unreachable!("these go to touches"),
                Signal::Display(on) => e.screen.set(on, w.now),
                Signal::QuickPanel => e.refresh.ask_show(w.now),
                Signal::CleanAsked => e.refresh.ask_clean(),
                Signal::Typing(on) => front.typing = on,
                Signal::Speed(on) => front.style = if on { Style::Speed } else { Style::Quality },
                Signal::App(name) => (front.app, front.follow_pen) = (name.into(), name == "sim.app"),
                Signal::Dry(at) => e.ask_dry(at),
                Signal::Ask(a) => e.ask(a, w.now),
            }
            e.front(front.clone());
        }
        let t = w.now;
        e.pass(w, new);
        e.pause(t - active)
    });
    Ok(COUNTERS.iter().map(|k| (*k, match *k {
        "syn_dropped" => e.pen.lost, "pen_resyncs" => e.pen.found,
        "pen_eager_strokes" => e.follow.strokes, "pen_eager_frames" => e.follow.pictures, "pen_eager_scrolls" => e.follow.scrolls, "pen_eager_aways" => e.follow.aways,
        "pen_idle_fulls" => e.redraw.boxes, "pen_idle_flips" => e.redraw.swaps, "predict_draws" => e.ink.tails_drawn, _ => -1,
    })).collect())
}

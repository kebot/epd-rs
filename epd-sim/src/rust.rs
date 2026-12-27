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
    fn read(&mut self, buffer: BufferId, at: Rect, f: &mut dyn FnMut(&Picture)) -> bool {
        f(&Picture::new(&mut self.buffers[buffer as usize].px, W as usize * 4));
        self.advance(self.now + READ_S * (at.w * at.h) as f64 / (W * H) as f64);
        true
    }
    fn edit(&mut self, buffer: BufferId, at: Rect, f: &mut dyn FnMut(&mut Picture)) -> bool {
        f(&mut Picture::new(&mut self.buffers[buffer as usize].px, W as usize * 4));
        if at.w * at.h * 8 > W * H { self.advance(self.now + EDIT_S * (at.w * at.h) as f64 / (W * H) as f64); }   // a pen's small box: part of the measured call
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
    let mut shown = w.front;
    turns(w, end, stops, look, &mut |w, _| {
        let new = std::mem::replace(&mut shown, w.front) != w.front;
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
        e.pass(w, new);
    });
    Ok(COUNTERS.iter().map(|k| (*k, match *k {
        "syn_dropped" => e.pen.lost, "pen_resyncs" => e.pen.found,
        "pen_eager_strokes" => e.follow.strokes, "pen_eager_frames" => e.follow.pictures, "pen_eager_scrolls" => e.follow.scrolls, "pen_eager_aways" => e.follow.aways,
        "pen_idle_fulls" => e.redraw.boxes, "pen_idle_flips" => e.redraw.swaps, "predict_draws" => e.ink.tails_drawn, _ => -1,
    })).collect())
}

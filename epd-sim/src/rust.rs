// SPDX-License-Identifier: AGPL-3.0-only
//! The Rust engine (../epd-engine) in the simulated tablet.
use crate::{engine::{turns, unknown, World, COUNTERS}, panel::{Rect as Box, Why as Reason}};
use epd_engine::{engine::{Config, Engine, Front, Pad}, host::{BufferId, Event, Host, PenNow, Why}, ink::Brush, pen::Digitizer};
use epd_hal::{Mode, Picture, Rect, Request, H, W};

/// Reading the whole picture on the tablet, seconds.
const READ_S: f64 = 0.037;

impl Host for World {
    fn now(&self) -> f64 { self.now }
    fn pen_event(&mut self) -> Option<Event> { self.queue.pop_front().map(|(t, kind, code, value)| Event { t, kind, code, value }) }
    fn pen_now(&mut self) -> Option<PenNow> { Some(PenNow { x: self.abs[0], y: self.abs[1], pressure: self.abs[2], near: self.keys[0], down: self.keys[1] }) }
    fn on_screen(&mut self) -> Option<BufferId> { Some(self.front as BufferId) }
    fn read(&mut self, buffer: BufferId, at: Rect, f: &mut dyn FnMut(&Picture)) -> bool {
        f(&Picture::new(&mut self.buffers[buffer as usize].px, W as usize * 4));
        self.advance(self.now + READ_S * (at.w * at.h) as f64 / (W * H) as f64);
        true
    }
    fn edit(&mut self, buffer: BufferId, _: Rect, f: &mut dyn FnMut(&mut Picture)) -> bool { f(&mut Picture::new(&mut self.buffers[buffer as usize].px, W as usize * 4)); true }
    fn send(&mut self, r: Request, why: Why) -> bool {
        let at = Box { x: r.at.x as usize, y: r.at.y as usize, w: r.at.w as usize, h: r.at.h as usize };
        self.update(at, r.wave as u8, r.mode == Mode::Full, match why { Why::Pen => Reason::Pen, Why::White => Reason::White, Why::Greys => Reason::Greys, Why::Settle => Reason::Settle })
    }
}

pub fn run(w: &mut World, conf: &[(String, i32)], end: f64, stops: &[f64], look: &mut dyn FnMut(&World)) -> Result<Vec<(&'static str, i64)>, String> {
    let mut c = Config::default();
    for (k, v) in conf {
        match k.as_str() {
            "go103_flight_ms" => c.go103_flight_ms = *v,
            "ink_min_ms" => c.ink_min_ms = *v,
            "pen_eager" => c.pen_eager = *v != 0,
            "pen_idle_full_ms" => c.pen_idle_full_ms = *v,
            "predict_ms" => c.predict_ms = *v,
            _ => return Err(unknown(k)),
        }
    }
    let mut e = Engine::new(c, Digitizer { x: W as i32 - 1, y: H as i32 - 1 });
    e.front(Front { app: "sim.app".into(), pad: w.notes.then(|| Pad { area: Rect::ALL, brush: Brush::default() }), follow_pen: !w.notes, finger: false });
    let t = w.now;
    e.start(w);
    w.now = t;   // the first picture was seen before the scene began
    turns(w, end, stops, look, &mut |w, new| e.pass(w, new));
    Ok(COUNTERS.iter().map(|k| (*k, match *k {
        "syn_dropped" => e.pen.lost, "pen_resyncs" => e.pen.found,
        "pen_eager_strokes" => e.follow.strokes, "pen_eager_frames" => e.follow.pictures, "pen_eager_scrolls" => e.follow.scrolls, "pen_eager_aways" => e.follow.aways,
        "pen_idle_fulls" => e.redraw.boxes, "pen_idle_flips" => e.redraw.swaps, "predict_draws" => e.ink.tails_drawn, _ => -1,
    })).collect())
}

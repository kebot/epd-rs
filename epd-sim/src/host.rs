// SPDX-License-Identifier: AGPL-3.0-only
//! The engine (../epd-engine) on the simulated tablet: its `Host`, and a stand-in for the loop that `epd-daemon/src/display.rs` runs on the real one (docs/adr/0002).
use crate::{panel::Rect as Area, world::{turns, Signal, World}};
use epd_engine::{engine::{Config, Engine, Front, Pad}, refresh::Style, host::{BufferId, Event, Host, PenNow, Why}, ink::Brush, pen::Digitizer, Mode, Picture, Rect, Request, H, W};

/// Reading the whole picture on the tablet, seconds.
const READ_S: f64 = 0.037;
/// Changing the whole picture, or putting it back: turns with a fast update of 28 and 74 % of it took 109 and 169 ms.
const EDIT_S: f64 = 0.09;

impl Host for World {
    fn now(&self) -> f64 { self.now }
    fn pen_event(&mut self) -> Option<Event> { self.queue.pop_front().map(|(t, kind, code, value)| Event { t, kind, code, value }) }
    fn touch_event(&mut self) -> Option<Event> { self.touches.pop_front().map(|(t, kind, code, value)| Event { t, kind, code, value }) }
    fn frames(&mut self) -> Option<i64> { Some(self.panel.updates.iter().filter(|u| u.back + 0.09 < self.now).map(|u| u.frames as i64).sum()) }
    fn battery_celsius(&mut self) -> i32 { self.panel.celsius - epd_engine::timing::WARMER }
    fn buffers(&mut self) -> Vec<BufferId> { (0..self.buffers.len() as BufferId).collect() }
    /// Grey stripes: nothing a page looks like.
    fn sleep_picture(&mut self) -> Option<Vec<u8>> { Some((0..W * H).map(|i| if (i / W / 100).is_multiple_of(2) { 0 } else { 136 }).collect()) }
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
            for l in ((y * row + at.x as usize * 4) & !63..y * row + (at.x + at.w) as usize * 4).step_by(64) { if cache[l..l + 64] != read[l..l + 64] { self.buffers[b].px[l..l + 64].copy_from_slice(&cache[l..l + 64]); } }
        }
        true
    }
    fn send(&mut self, r: Request, why: Why) -> bool {
        let at = Area { x: r.at.x as usize, y: r.at.y as usize, w: r.at.w as usize, h: r.at.h as usize };
        self.update(at, r.wave as u8, r.mode == Mode::Full, why.into())
    }
}

fn unknown(k: &str) -> String { format!("no setting {k:?} here; known: {}", Config::NAMES.join(", ")) }

/// The engine's main loop until `end`. `look` sees the world at each of the moments `stops`. Gives back the engine's counters.
pub fn run(w: &mut World, conf: &[(String, i32)], end: f64, stops: &[f64], look: &mut dyn FnMut(&World)) -> Result<Vec<(&'static str, i64)>, String> {
    let mut c = Config::default();
    use epd_engine::engine::TrialMode;
    let mut device_trial = TrialMode::Off;
    for (k, v) in conf {
        if k == "adaptive_trial" {
            device_trial = match *v {
                0 => TrialMode::Off, 1 => TrialMode::ObserveFirst, 2 => TrialMode::PlainBlackPen,
                _ => return Err("adaptive_trial must be 0, 1 or 2".into()),
            };
            continue;
        }
        if !c.set(k, *v) { return Err(unknown(k)); } }
    if device_trial != TrialMode::Off && !w.notes {
        if let Some(trace) = &mut w.ink_trace { trace.enable_device_scoring()?; }
    }
    let observe_pen = c.pen_eager;
    let mut e = Engine::new(c, Digitizer { x: W as i32 - 1, y: H as i32 - 1 });
    let mut front = Front { app: "sim.app".into(), pad: w.notes.then(|| Pad { area: Rect::ALL, brush: Brush::default() }), follow_pen: !w.notes, ..Front::default() };
    e.front(front.clone());
    let t = w.now;
    e.start(w);
    w.now = t;   // the first picture was seen before the scene began
    // as on the tablet: a new picture is noticed by its buffer, and after three more the same buffer is back
    let (mut shown, mut active) = (w.front, w.now);
    turns(w, end, stops, look, &mut |w| {
        let new = std::mem::replace(&mut shown, w.front) != w.front;
        if new || !w.arrived.is_empty() || !w.queue.is_empty() || !w.touches.is_empty() { active = w.now; }
        while let Some(s) = w.arrived.pop_front() {
            match s {
                Signal::Touch(..) => unreachable!("these go to touches"),
                Signal::Display(on) => e.display(on, w.now),
                Signal::QuickPanel => e.ask_show(w.now),
                Signal::CleanAsked => e.ask_clean(),
                Signal::Typing(on) => front.typing = on,
                Signal::Speed(on) => front.style = if on { Style::Speed } else { Style::Quality },
                Signal::App(name) => (front.app, front.follow_pen) = (name.into(), name == "sim.app"),
                Signal::Dry(at) => e.ask_dry(at),
                Signal::Ask(a) => e.ask(a, w.now),
            }
            e.front(front.clone());
        }
        let t = w.now;
        if let Some(trace) = &mut w.ink_trace { trace.observe(t, &w.buffers[w.front].px, w.lost, observe_pen && front.follow_pen && front.pad.is_none()); }
        e.adaptive_trial(if front.follow_pen && front.pad.is_none() && e.display_on() { device_trial } else { TrialMode::Off });
        e.pass(w, new);
        if w.ink_trace.is_some() { w.repair_ink(); }
        e.pause(t - active)
    });
    let mut counters = e.counters().to_vec();
    if device_trial != TrialMode::Off { counters.push(("adaptive_sends", e.reconstructed())); }
    Ok(counters)
}

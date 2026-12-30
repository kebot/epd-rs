// SPDX-License-Identifier: AGPL-3.0-only
//! The engine's `Host` on the real tablet.
use epd_boox::{tablet::Tablet, Display, Result};
use epd_engine::{host::{BufferId, Event, Host, PenNow, Why}, pen::Digitizer, Mode, Picture, Rect, Request, H, W};
use epd_linux::{input::{self, Device, Raw}, monotonic};
use std::{collections::VecDeque, fs::{self, File}, io::Write};

/// The battery's temperature in tenths of a degree: the panel's own is not given.
const BATTERY_TEMP: &str = "/sys/class/power_supply/battery/temp";
const PICTURES: [&str; 3] = ["/data/user_de/0/com.bookedos.epdsettings/files/sleep_user.gray", "/data/local/onyx/sleep.gray", "/system/etc/go103-sleep.gray"];

pub struct Glass {
    pub screen: Tablet, pen: Option<Device>, touch: Option<Device>,
    pen_events: VecDeque<Raw>, touch_events: VecDeque<Raw>,
    shown: Option<BufferId>,
    pub sleep_picture: bool,
    pub trace: Option<File>,
    /// Updates sent, and refused, by reason.
    pub sent: [u64; Why::ALL.len()], pub refused: u64,
    updates: u64,
    warm: (f64, i32),
    /// What the sampled picture was, on pages that change without a new buffer.
    sample: Option<u64>,
}
fn event((t, kind, code, value): Raw) -> Event { Event { t, kind, code, value } }

impl Glass {
    pub fn new() -> Result<Glass> {
        let screen = Tablet::drive()?;
        let (pen, touch) = input::find();
        for (what, d) in [("pen", &pen), ("touch screen", &touch)] { match d { Some(d) => say!("epdbridge: the {what}: {}", d.name), None => say!("epdbridge: no {what} found") } }
        Ok(Glass { screen, pen, touch, pen_events: VecDeque::new(), touch_events: VecDeque::new(), shown: None, sleep_picture: true, trace: None, sent: [0; Why::ALL.len()], refused: 0, updates: 0, warm: (f64::MIN, 25), sample: None })
    }
    pub fn digitizer(&self) -> Digitizer { let max = |c| self.pen.as_ref().and_then(|p| p.axis(c)).map_or(1, |a| a.1); Digitizer { x: max(input::X), y: max(input::Y) } }
    /// The touch screen lies as the panel does: its X runs down the page. How far.
    pub fn touch_length(&self) -> i32 { self.touch.as_ref().and_then(|t| t.axis(input::MT_X)).map_or(W as i32, |a| a.1) }
    /// Has Android shown another picture since the last look?
    pub fn new_picture(&mut self) -> bool {
        let Some(b) = self.screen.showing() else { return false };
        let new = self.shown != Some(b);
        if new { self.shown = Some(b); self.sample = None; }
        new
    }
    /// Has the picture changed inside the same buffer? (`pace::sample`)
    pub fn changed_inside(&mut self) -> bool {
        let Some(b) = self.shown else { return false };
        let mut h = None;
        if !self.screen.rows(b, Rect::ALL, false, &mut |p| h = Some(crate::pace::sample(p))) { return false; }
        let Some(h) = h else { return false };
        self.sample.replace(h).is_some_and(|old| old != h)
    }
    /// Until the pen or a finger does something, or this long.
    pub fn wait(&self, seconds: f64) { epd_linux::wait(&[&self.pen, &self.touch].into_iter().flatten().map(Device::file).collect::<Vec<_>>(), seconds); }
    /// A line for the trace: what, when it began, how long it took, and more.
    pub fn note(&mut self, what: char, since: f64, more: std::fmt::Arguments) {
        let ms = (monotonic() - since) * 1000.0;
        if let Some(f) = &mut self.trace { let _ = f.write_all(format!("{what} {since:.6} {ms:.1} {more}\n").as_bytes()); }
    }
    fn next(device: &mut Option<Device>, events: &mut VecDeque<Raw>) -> Option<Event> {
        if events.is_empty() { if let Some(Err(e)) = device.as_mut().map(|d| d.read(events)) { say!("epdbridge: an input device is gone: {e}"); *device = None; } }
        events.pop_front().map(event)
    }
}

impl Host for Glass {
    fn now(&self) -> f64 { monotonic() }
    fn pen_event(&mut self) -> Option<Event> { Self::next(&mut self.pen, &mut self.pen_events) }
    fn touch_event(&mut self) -> Option<Event> { Self::next(&mut self.touch, &mut self.touch_events) }
    fn pen_now(&mut self) -> Option<PenNow> {
        let p = self.pen.as_ref()?;
        let [touch, pen, brush, rubber] = p.keys([input::TOUCH, input::TOOL_PEN, input::TOOL_BRUSH, input::TOOL_RUBBER])?;
        Some(PenNow { x: p.axis(input::X)?.0, y: p.axis(input::Y)?.0, pressure: p.axis(input::PRESSURE)?.0, near: pen || brush || rubber, down: touch })
    }
    fn frames(&mut self) -> Option<i64> { self.screen.status().ok().map(|s| s.frames as i64) }
    fn battery_celsius(&mut self) -> i32 {
        let t = self.now();
        if t - self.warm.0 > 30.0 { let c = fs::read_to_string(BATTERY_TEMP).ok().and_then(|s| s.trim().parse::<i32>().ok()); self.warm = (t, c.map_or(25, |c| c / 10)); }
        self.warm.1
    }
    fn buffers(&mut self) -> Vec<BufferId> { self.screen.held() }
    fn sleep_picture(&mut self) -> Option<Vec<u8>> {
        if !self.sleep_picture { return None; }
        PICTURES.iter().filter_map(|p| fs::read(p).ok()).find(|b| b.len() == (W * H) as usize)
    }
    fn on_screen(&mut self) -> Option<BufferId> { self.screen.showing() }
    fn idle(&mut self, seconds: f64) { std::thread::sleep(std::time::Duration::from_secs_f64(seconds)); }
    fn read(&mut self, buffer: BufferId, at: Rect, f: &mut dyn FnMut(&Picture)) -> bool {
        let t = self.now();
        let ok = self.screen.rows(buffer, at, false, &mut |p| f(p));
        self.note('L', t, format_args!("{}x{}", at.w, at.h));
        ok
    }
    fn sample_rows(&mut self, buffer: BufferId, at: Rect, every: u32, f: &mut dyn FnMut(u32, &Picture)) {
        let t = self.now();
        self.screen.sample_rows(buffer, at, every, f);
        self.note('L', t, format_args!("{}x{}", at.w, at.h.div_ceil(every)));
    }
    fn edit(&mut self, buffer: BufferId, at: Rect, f: &mut dyn FnMut(&mut Picture)) -> bool { self.screen.rows(buffer, at, true, f) }
    fn send(&mut self, r: Request, why: Why) -> bool {
        let t = self.now();
        let answer = self.screen.update(r);
        self.note('U', t, format_args!("{}x{}", r.at.w, r.at.h));
        self.updates += 1;
        if let Some(f) = &mut self.trace {
            let at = r.at;
            let _ = writeln!(f, "{t:.6} {} {} {} {} {} {} {} {} {} -1", self.updates, why.name(), r.wave as u32, (r.mode == Mode::Full) as u8, at.x, at.y, at.w, at.h, if answer.is_ok() { 0 } else { -1 });
        }
        match answer {
            Ok(_) => { self.sent[why as usize] += 1; true }
            Err(e) => { self.refused += 1; if self.refused % 200 == 1 { say!("epdbridge: update refused ({} so far): {e}", self.refused); } false }
        }
    }
}

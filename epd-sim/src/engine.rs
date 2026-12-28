// SPDX-License-Identifier: AGPL-3.0-only
//! The tablet round the engine: kernel queue of the pen, the compositor's buffers, the clock. The C functions call in here.
use crate::panel::{Panel, Rect, Why, H, W};
use std::{collections::VecDeque, ffi::CString, os::raw::c_char, sync::Mutex};

/// What an app does to its picture. Panel coordinates.
#[derive(Clone, Debug)]
pub enum Op { Line { a: (i32, i32), b: (i32, i32), width: i32, shade: u8 }, Fill { at: Rect, shade: u8 }, Scroll { by: i32 } }
#[derive(Clone, Debug)]
pub struct Flip { pub t: f64, pub ops: Vec<Op> }
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Pen { Near, Down, Move, Up, Away }
#[derive(Clone, Copy, Debug)]
pub struct Sample { pub t: f64, pub kind: Pen, pub x: i32, pub y: i32 }

/// What reaches the engine besides the pen and the pictures.
#[derive(Clone, Debug)]
pub enum Signal {
    /// The touch screen: kind, code, value.
    Touch(u16, u16, i32),
    Display(bool), QuickPanel, CleanAsked, Typing(bool), Speed(bool), /** Another app is in front, one whose pen is not followed unless it is "sim.app", the first one. */ App(&'static str), Ask(epd_engine::ask::Ask),
    /// The app has drawn a finished stroke itself, in this box.
    Dry(epd_hal::Rect),
}

/// What the plane shows. The compositor draws anew only what the app changed, so what the engine wrote elsewhere stays.
pub(crate) struct Buffer { pub(crate) px: Vec<u8>, stale: Vec<Rect> }
#[repr(C)]
pub struct InputEvent { sec: i64, usec: i64, ty: u16, code: u16, value: i32 }

const EVENTS: usize = 64; // the kernel's queue for one reader

pub struct World {
    pub now: f64, pub panel: Panel, pub copy_at: f64,
    /// Our own notes app is in front: the engine draws the ink.
    pub notes: bool,
    /// The app's picture as it means it, 4 bytes a pixel.
    picture: Vec<u8>, pub(crate) buffers: Vec<Buffer>, pub(crate) front: usize, id: u32,
    flips: Vec<Flip>, next_flip: usize, pen: Vec<Sample>, next_pen: usize,
    pub(crate) queue: VecDeque<(f64, u16, u16, i32)>, pub(crate) abs: [i32; 3], pub(crate) keys: [bool; 2], pub lost: usize,
    pub signals: VecDeque<(f64, Signal)>, pub(crate) arrived: VecDeque<Signal>, pub(crate) touches: VecDeque<(f64, u16, u16, i32)>,
    /// (time the picture came up, how many flips are in it)
    pub shown: Vec<f64>,
    /// When each of them was finished. The screen names a buffer first; the graphics chip draws the picture into it only then
    /// (measured with the engine stopped, 2026-12-28: every one of 130 pictures). Until then it holds the picture before the last.
    pub finished: Vec<f64>, pub drawing_s: f64, unfinished: Option<f64>,
    /// All that was ever drawn: an app draws its page anew in every picture, over whatever the engine left there.
    drawn_in: Option<Rect>,
    /// Each look at the whole picture, or a good part of it: when, and how long it took.
    pub looks: Vec<(f64, f64)>,
    /// Moments the engine does nothing at all (seconds from, to): a screenshot holding its loop.
    pub stalls: Vec<(f64, f64)>,
}

fn paint(px: &mut [u8], x: i32, y: i32, v: u8) {
    if x >= 0 && y >= 0 && (x as usize) < W && (y as usize) < H { let i = (y as usize * W + x as usize) * 4; px[i..i + 3].fill(v); }
}
fn apply(px: &mut [u8], op: &Op) {
    match *op {
        Op::Fill { at, shade } => for y in at.y..(at.y + at.h).min(H) { for p in px[(y * W + at.x) * 4..(y * W + (at.x + at.w).min(W)) * 4].as_chunks_mut::<4>().0 { p[..3].fill(shade); } },
        Op::Line { a, b, width, shade } => {
            let (dx, dy) = (b.0 - a.0, b.1 - a.1);
            let n = dx.abs().max(dy.abs()).max(1);
            let r = width as f64 / 2.0;
            let k = r.ceil() as i32;
            for i in 0..=n {
                let (cx, cy) = (a.0 + dx * i / n, a.1 + dy * i / n);
                for y in -k..=k { for x in -k..=k { if ((x * x + y * y) as f64) <= r * r { paint(px, cx + x, cy + y, shade); } } }
            }
        }
        Op::Scroll { by } => for y in 0..H {   // along the page, which is panel X
            let row = &mut px[y * W * 4..(y + 1) * W * 4];
            let n = by.unsigned_abs() as usize * 4;
            if by >= 0 { row.copy_within(..W * 4 - n, n); row[..n].fill(255) } else { row.copy_within(n.., 0); row[W * 4 - n..].fill(255) }
        },
    }
}

/// The part of the panel an operation changes.
fn touched(op: &Op) -> Option<Rect> {
    let (l, t, r, b) = match *op {
        Op::Fill { at, .. } => (at.x as i32, at.y as i32, (at.x + at.w) as i32, (at.y + at.h) as i32),
        Op::Line { a, b, width, .. } => (a.0.min(b.0) - width, a.1.min(b.1) - width, a.0.max(b.0) + width + 1, a.1.max(b.1) + width + 1),
        Op::Scroll { .. } => (0, 0, W as i32, H as i32),
    };
    let (l, t, r, b) = (l.max(0), t.max(0), r.min(W as i32), b.min(H as i32));
    (r > l && b > t).then(|| Rect { x: l as usize, y: t as usize, w: (r - l) as usize, h: (b - t) as usize })
}

impl World {
    pub fn new(page: &[Op], flips: Vec<Flip>, pen: Vec<Sample>) -> World {
        let mut px = vec![255u8; W * H * 4];
        for op in page { apply(&mut px, op); }
        let luma: Vec<u8> = px.as_chunks::<4>().0.iter().map(|p| p[1]).collect();
        World { now: 1.0, panel: Panel::new(&luma), copy_at: 1.0, notes: false, buffers: (0..2).map(|_| Buffer { px: px.clone(), stale: vec![] }).collect(), picture: px, front: 0, id: 1, flips, next_flip: 0, pen, next_pen: 0,
            queue: VecDeque::new(), abs: [-1, -1, 0], keys: [false; 2], lost: 0, signals: VecDeque::new(), arrived: VecDeque::new(), touches: VecDeque::new(), shown: vec![], finished: vec![], drawing_s: 0.0, unfinished: None, drawn_in: None, looks: vec![], stalls: vec![] }
    }
    /// The model the C engine was held against has three buffers.
    pub(crate) fn third_buffer(&mut self) { self.buffers.push(Buffer { px: self.picture.clone(), stale: vec![] }); }
    /// The app's own picture there: what the glass ought to show.
    pub fn luma(&self, x: usize, y: usize) -> u8 { self.picture[(y * W + x) * 4 + 1] }
    pub fn picture_id(&self) -> u32 { self.id }
    pub(crate) fn next_event(&self) -> f64 {
        let f = self.flips.get(self.next_flip).map_or(f64::MAX, |f| f.t);
        let f = self.signals.front().map_or(f, |s| s.0.min(f)).min(self.unfinished.unwrap_or(f64::MAX));
        self.pen.get(self.next_pen).map_or(f, |p| p.t.min(f))
    }
    /// Time passes: the pen moves on, the app shows its pictures, the panel drives.
    pub fn advance(&mut self, to: f64) {
        loop {
            let t = self.next_event();
            if t > to { break; }
            self.now = self.now.max(t);
            if self.unfinished.is_some_and(|u| u <= t) { self.finish(); }
            else if self.pen.get(self.next_pen).is_some_and(|p| p.t <= t) { let s = self.pen[self.next_pen]; self.next_pen += 1; self.pen_event(s); }
            else if self.signals.front().is_some_and(|s| s.0 <= t) { match self.signals.pop_front().unwrap() { (t, Signal::Touch(k, c, v)) => self.touches.push_back((t, k, c, v)), (_, s) => self.arrived.push_back(s) } }
            else { self.flip(); }
        }
        self.now = self.now.max(to);
        self.panel.settle_to(self.now);
    }
    fn flip(&mut self) {
        if self.unfinished.is_some() { self.finish(); }   // the chip draws one after the other
        for op in &self.flips[self.next_flip].ops { apply(&mut self.picture, op); if let Some(r) = touched(op) { self.drawn_in = Some(self.drawn_in.map_or(r, |a| a.with(r))); for b in &mut self.buffers { b.stale.push(r) } } }
        self.next_flip += 1;
        self.front = (self.front + 1) % self.buffers.len();
        self.id += 1;
        self.shown.push(self.now);
        self.unfinished = Some(self.now + self.drawing_s);
        if self.drawing_s == 0.0 { self.finish(); }
    }
    /// The picture is in its buffer.
    fn finish(&mut self) {
        let b = &mut self.buffers[self.front];
        if self.drawing_s > 0.0 { b.stale.clear(); b.stale.extend(self.drawn_in); }
        for r in b.stale.drain(..) { for y in r.y..r.y + r.h { let k = (y * W + r.x) * 4..(y * W + r.x + r.w) * 4; b.px[k.clone()].copy_from_slice(&self.picture[k]); } }
        self.unfinished = None;
        self.finished.push(self.now);
    }
    /// The update call: it copies the picture on the screen and holds its caller meanwhile. False: not a box on the panel.
    pub fn update(&mut self, at: Rect, wave: u8, full: bool, why: Why) -> bool {
        if at.w == 0 || at.h == 0 || at.x + at.w > W || at.y + at.h > H { return false; }
        let (call, id, took) = (self.now, self.id, self.panel.call_time(self.now));
        self.advance(call + took * self.copy_at);
        let (px, copied) = (&self.buffers[self.front].px, self.now);
        self.panel.update(call, copied, at, wave, full, why, self.id != id, |x, y| px[(y * W + x) * 4 + 1]);
        self.advance(call + took);
        self.panel.call_ended(self.now);
        true
    }
    fn pen_event(&mut self, s: Sample) {
        let mut ev = vec![];
        let press = match s.kind { Pen::Down | Pen::Move => 2000, _ => 0 };
        for (k, (code, v)) in [(0u16, s.x), (1, s.y), (24, press)].into_iter().enumerate() {
            if self.abs[k] != v { self.abs[k] = v; ev.push((3, code, v)); }   // the kernel passes on only what changed
        }
        let key = match s.kind { Pen::Near => Some((0, 0x142, 1)), Pen::Away => Some((0, 0x142, 0)), Pen::Down => Some((1, 0x14a, 1)), Pen::Up => Some((1, 0x14a, 0)), Pen::Move => None };
        if let Some((k, code, v)) = key { self.keys[k] = v == 1; ev.push((1, code, v)); }
        ev.push((0, 0, 0));
        for (ty, code, v) in ev {
            if self.queue.len() >= EVENTS { self.lost += self.queue.len(); self.queue.clear(); self.queue.push_back((s.t, 0, 3, 0)); }
            self.queue.push_back((s.t, ty, code, v));
        }
    }
}

static BUSY: Mutex<()> = Mutex::new(()); // the C side is one daemon with global state: one run at a time
static mut WORLD: *mut World = std::ptr::null_mut();
fn world<'a>() -> &'a mut World { unsafe { &mut *WORLD } }

extern "C" {
    fn sim_start(w: i32, h: i32, notes: i32);
    fn sim_pass(new_picture: i32);
    fn sim_set(key: *const c_char, v: i32) -> i32;
    fn sim_counter(key: *const c_char) -> i64;
}
#[no_mangle] extern "C" fn sim_now() -> f64 { world().now }
#[no_mangle] extern "C" fn sim_spend(ms: f64) { let w = world(); w.advance(w.now + ms / 1000.0) }
#[no_mangle] extern "C" fn sim_pen_abs(code: i32) -> i32 { world().abs[match code { 0 => 0, 1 => 1, _ => 2 }] }
#[no_mangle] extern "C" fn sim_pen_keys(kb: *mut u8, n: i32) {
    for (k, code) in [0x142usize, 0x14a].into_iter().enumerate() {
        if world().keys[k] && code / 8 < n as usize { unsafe { *kb.add(code / 8) |= 1 << (code % 8) } }
    }
}
#[no_mangle] extern "C" fn sim_pen_read(ev: *mut InputEvent) -> i32 {
    let Some((t, ty, code, value)) = world().queue.pop_front() else { return 0 };
    unsafe { *ev = InputEvent { sec: t as i64, usec: (t.fract() * 1e6) as i64, ty, code, value } }
    1
}
#[no_mangle] extern "C" fn sim_plane(id: *mut u32) -> *mut u8 { let w = world(); unsafe { *id = w.id } w.buffers[w.front].px.as_mut_ptr() }
#[no_mangle] extern "C" fn sim_update(l: u32, t: u32, w: u32, h: u32, wave: i32, full: i32, why: i32) -> i32 {
    let at = Rect { x: l as usize, y: t as usize, w: w as usize, h: h as usize };
    if world().update(at, wave as u8, full != 0, [Why::Pen, Why::White, Why::Greys, Why::Settle][why as usize]) { 0 } else { -1 }
}

pub const COUNTERS: &[&str] = &["syn_dropped", "pen_resyncs", "pen_eager_strokes", "pen_eager_frames", "pen_eager_scrolls", "pen_eager_aways", "pen_idle_fulls", "pen_idle_flips", "predict_draws"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// The functions of epdbridge.c, which run on the tablet.
    C,
    /// ../epd-engine.
    Rust,
}
impl Kind {
    /// EPD_ENGINE=c or rust; c if it is not set.
    pub fn from_env() -> Kind { match std::env::var("EPD_ENGINE").as_deref() { Ok("rust") => Kind::Rust, Ok("c") | Err(_) => Kind::C, Ok(o) => panic!("EPD_ENGINE is c or rust, not {o:?}") } }
}

pub(crate) fn unknown(k: &str) -> String { format!("no setting {k:?} here; known: go103_flight_ms, pen_idle_full_ms, pen_eager, ink_min_ms, predict_ms") }

/// The engine's main loop until `end`. `look` sees the world at each of the moments `stops`.
pub fn run(kind: Kind, w: &mut World, conf: &[(String, i32)], end: f64, stops: &[f64], look: &mut dyn FnMut(&World)) -> Result<Vec<(&'static str, i64)>, String> {
    match kind { Kind::C => run_c(w, conf, end, stops, look), Kind::Rust => crate::rust::run(w, conf, end, stops, look) }
}

/// One turn after the other, time passing between them where the engine spent none.
pub(crate) fn turns(w: &mut World, end: f64, stops: &[f64], look: &mut dyn FnMut(&World), pass: &mut dyn FnMut(&mut World, bool) -> f64) {
    let (mut seen, mut stop, mut stalls) = (w.id, 0, w.stalls.clone());
    while w.now < end {
        if let Some(k) = stalls.iter().position(|s| s.0 <= w.now) { let s = stalls.remove(k); w.advance(s.1); }
        let (t, new) = (w.now, w.id != seen);
        seen = w.id;
        let pause = pass(w, new);
        if w.now == t { let next = w.next_event().min(t + pause).max(t + 0.0005); w.advance(next); }
        while stop < stops.len() && stops[stop] <= w.now { look(w); stop += 1; }
    }
    let rest = w.panel.at_rest(); w.advance(rest);   // what is under way still lands
    while stop < stops.len() { look(w); stop += 1; }
}

fn run_c(w: &mut World, conf: &[(String, i32)], end: f64, stops: &[f64], look: &mut dyn FnMut(&World)) -> Result<Vec<(&'static str, i64)>, String> {
    let _one = BUSY.lock().unwrap_or_else(|e| e.into_inner());
    unsafe { WORLD = w; sim_start(W as i32, H as i32, (*WORLD).notes as i32); }
    for (k, v) in conf { if unsafe { sim_set(CString::new(k.as_str()).unwrap().as_ptr(), *v) } == 0 { return Err(unknown(k)); } }
    // inside a pass the world is reached through WORLD only
    turns(w, end, stops, look, &mut |w, new| unsafe { WORLD = w; sim_pass(new as i32); 0.008 });
    Ok(COUNTERS.iter().map(|k| (*k, unsafe { sim_counter(CString::new(*k).unwrap().as_ptr()) })).collect())
}

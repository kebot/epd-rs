// SPDX-License-Identifier: AGPL-3.0-only
//! What happens in a test: a pen, an app, and time. Positions are as the reader holds the tablet: 1860 across, 2480 down.
use crate::world::{Flip, Op, Pen, Sample, Signal, World};
use crate::panel::{Rect, Update, H};
use serde::Deserialize;
use crate::adaptive::{Mode, Trace};

pub type At = (i32, i32);
/// A position on the page: 0..1860 from the left, 0..2480 from the top.
pub fn at(x: i32, y: i32) -> At { (x, y) }
/// On the page to on the panel, and back.
pub fn to_panel(p: At) -> At { (p.1, H as i32 - 1 - p.0) }
pub fn to_page(x: usize, y: usize) -> (usize, usize) { (H - 1 - y, x) }
fn finger(signal: &mut dyn FnMut(f64, Signal), t: f64, at: Option<At>) {
    let e = match at { Some(p) => { let p = to_panel(p); vec![(3, 0x39, 1), (3, 0x35, p.0), (3, 0x36, p.1)] } None => vec![(3, 0x39, -1)] };
    for (k, c, v) in e.into_iter().chain([(0, 0, 0)]) { signal(t, Signal::Touch(k, c, v)); }
}
fn box_to_panel(a: At, b: At) -> Rect {
    let (l, r, t, d) = (a.0.min(b.0), a.0.max(b.0), a.1.min(b.1), a.1.max(b.1));
    Rect { x: t.max(0) as usize, y: (H as i32 - 1 - r).max(0) as usize, w: (d - t + 1) as usize, h: (r - l + 1) as usize }
}

/// How an app answers the pen.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Tool { Ink, Rectangle, Scroll }

/// An app that draws its own ink. The presets follow what `tools/pendemo` measured on the tablet.
#[derive(Clone, Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct App {
    pub tool: Tool,
    /// 0 black to 255 white.
    pub shade: u8,
    pub width: i32,
    /// From a pen sample to the picture that holds it, ms.
    pub delay_ms: f64,
    /// Between two pictures while drawing, ms.
    pub picture_ms: f64,
    /// Pictures lag by up to this much more than `delay_ms`, now more, now less: a browser under load.
    pub swing_ms: f64,
    /// Of every other stroke the end shows only this long after the lift; 0: with the rest.
    pub tail_ms: f64,
    /// From a new picture's announcement to its being drawn, ms: half of them, on the tablet.
    pub drawing_ms: f64,
    /// Our own notes app: the engine draws the ink, the app adds the finished stroke after the lift.
    pub notes: bool,
}
impl Default for App { fn default() -> App { App::plain() } }
impl App {
    /// An ordinary Android drawing app.
    pub fn plain() -> App { App { tool: Tool::Ink, shade: 0, width: 5, delay_ms: 34.0, picture_ms: 13.0, swing_ms: 0.0, tail_ms: 0.0, drawing_ms: 3.5, notes: false } }
    /// Google's Ink API: quicker.
    pub fn ink_api() -> App { App { delay_ms: 8.0, drawing_ms: 9.0, ..App::plain() } }
    /// A quick app whose ink is a dark grey, not black.
    pub fn dark_grey() -> App { App { shade: 30, ..App::plain() } }
    /// Excalidraw in the browser: dark grey, and its ink comes 0.11 to 0.27 s after the pen, in bursts, the end of a stroke often
    /// 0.3 s after the lift (4 runs of 7 strokes, 2026-12-27; `recordings/excalidraw-*`).
    pub fn excalidraw() -> App { App { width: 4, delay_ms: 110.0, swing_ms: 160.0, picture_ms: 27.0, tail_ms: 320.0, ..App::dark_grey() } }
    /// BookedOS Notes: the engine draws the ink under the pen, the app the finished stroke `delay_ms` after the lift.
    pub fn notes() -> App { App { notes: true, width: 3, delay_ms: 60.0, ..App::plain() } }
    pub fn shade(self, shade: u8) -> App { App { shade, ..self } }
    pub fn tool(self, tool: Tool) -> App { App { tool, ..self } }
}

/// One pen stroke through the given points.
#[derive(Clone, Debug)]
pub struct Stroke { points: Vec<At>, ms: f64 }
impl Stroke {
    pub fn line(a: At, b: At) -> Stroke { Stroke { points: vec![a, b], ms: 500.0 } }
    pub fn through(points: &[At]) -> Stroke { assert!(!points.is_empty(), "a stroke needs a point"); Stroke { points: points.to_vec(), ms: 500.0 } }
    /// A wave from a to b, like a line of handwriting.
    pub fn scribble(a: At, b: At) -> Stroke {
        let points = (0..=60).map(|i| { let f = i as f64 / 60.0; (a.0 + ((b.0 - a.0) as f64 * f) as i32, a.1 + ((b.1 - a.1) as f64 * f + 45.0 * (f * 38.0).sin()) as i32) }).collect();
        Stroke { points, ms: 900.0 }
    }
    pub fn dot(p: At) -> Stroke { Stroke { points: vec![p], ms: 60.0 } }
    pub fn over_ms(self, ms: u32) -> Stroke { Stroke { ms: ms as f64, ..self } }
    fn point(&self, f: f64) -> At {
        let len = |a: At, b: At| (((b.0 - a.0).pow(2) + (b.1 - a.1).pow(2)) as f64).sqrt();
        let all: f64 = self.points.windows(2).map(|w| len(w[0], w[1])).sum();
        let mut left = all * f;
        for w in self.points.windows(2) {
            let l = len(w[0], w[1]);
            if left <= l && l > 0.0 { return (w[0].0 + ((w[1].0 - w[0].0) as f64 * left / l).round() as i32, w[0].1 + ((w[1].1 - w[0].1) as f64 * left / l).round() as i32); }
            left -= l;
        }
        *self.points.last().unwrap()
    }
}

#[derive(Clone)]
enum Act { Stroke(Stroke), Wait(f64), Paint { a: At, b: At, shade: u8 }, Stall(f64), Signal(Signal), Swipe { a: At, b: At, ms: f64, fling_ms: f64 }, Tap(At) }

/// A test's story, written in the order it happens.
#[derive(Clone)]
pub struct Scene { mode: Option<Mode>, pressure: fn(f64) -> i32, width_curve: Option<fn(i32) -> i32>, pub name: String, app: App, page: Vec<Op>, acts: Vec<Act>, conf: Vec<(String, i32)>, copy_at: f64, celsius: i32, given: Option<(Vec<Sample>, Vec<Flip>)> }

const SAMPLE_S: f64 = 0.0031; // the pen's own pace
const START: f64 = 1.1;
/// The screen shows 40 pictures a second and no more: what an app draws sooner goes into the next one.
const PICTURE_S: f64 = 0.025;
/// How much of `swing_ms` one picture after another lags.
const SWING: [f64; 8] = [0.6, 0.9, 0.5, 0.3, 0.7, 1.0, 0.4, 0.2];

/// A story in times: what the pen does, what the app shows, when the engine is held up.
#[derive(Default)]
struct Story { pen: Vec<Sample>, flips: Vec<Flip>, stalls: Vec<(f64, f64)>, end: f64,
    /// Which pen samples each picture was the first to hold: up to this one, in the picture of this time.
    held: Vec<(f64, f64)> }

impl Scene {
    pub fn new(app: App) -> Scene { Scene { mode: None, pressure: |_| 2000, width_curve: None, name: "scene".into(), app, page: vec![], acts: vec![], conf: vec![], copy_at: 1.0, celsius: 30, given: None } }
    /// Recorded input instead of a story; see `recording`.
    pub fn recorded(app: App, pen: Vec<Sample>, flips: Vec<Flip>) -> Scene { Scene { given: Some((pen, flips)), ..Scene::new(app) } }
    /// Simulator only. Drawing modes explicitly opt into temporary black ink.
    pub fn adaptive(mut self, mode: Mode) -> Self { self.mode = Some(mode); self }
    /// Pressure by fraction of a stroke and the app's independent response to it.
    pub fn pressure(mut self, input: fn(f64) -> i32, width: fn(i32) -> i32) -> Self {
        self.pressure = input;
        self.width_curve = Some(width);
        self
    }
    pub fn named(mut self, name: &str) -> Scene { self.name = name.into(); self }
    /// What is on the page before anything happens.
    pub fn page(mut self, a: At, b: At, shade: u8) -> Scene { self.page.push(Op::Fill { at: box_to_panel(a, b), shade }); self }
    pub fn pen(mut self, s: Stroke) -> Scene { self.acts.push(Act::Stroke(s)); self }
    pub fn wait_ms(mut self, ms: u32) -> Scene { self.acts.push(Act::Wait(ms as f64)); self }
    /// The app paints a box now (a menu, a panel), and time goes on.
    pub fn app_paints(mut self, a: At, b: At, shade: u8) -> Scene { self.acts.push(Act::Paint { a, b, shade }); self }
    /// The next stroke begins, and this long after that the engine is held up (a screenshot): pen events get lost.
    pub fn engine_held_ms(mut self, ms: u32) -> Scene { self.acts.push(Act::Stall(ms as f64)); self }
    /// A setting of epd.conf, by its name there.
    pub fn set(mut self, key: &str, v: i32) -> Scene { self.conf.push((key.into(), v)); self }
    /// When in the update call the driver copies the picture: 0 at its start, 1 at its end.
    pub fn copy_at(mut self, part: f64) -> Scene { self.copy_at = part.clamp(0.0, 1.0); self }
    /// How long the app's pictures take to be drawn, once announced.
    pub fn drawing_ms(mut self, ms: f64) -> Scene { self.app.drawing_ms = ms; self }
    pub fn celsius(mut self, c: i32) -> Scene { self.celsius = c; self }

    /// Something happens that is neither pen nor picture. The Rust engine only.
    pub fn signal(mut self, s: Signal) -> Scene { self.acts.push(Act::Signal(s)); self }
    /// A finger drags the page along, and the page runs on for `fling_ms` after it. The Rust engine only.
    pub fn swipe(mut self, a: At, b: At, ms: u32, fling_ms: u32) -> Scene { self.acts.push(Act::Swipe { a, b, ms: ms as f64, fling_ms: fling_ms as f64 }); self }
    /// A finger's tap; what the app does about it comes with the next acts.
    pub fn tap(mut self, p: At) -> Scene { self.acts.push(Act::Tap(p)); self }

    fn signals(&self) -> std::collections::VecDeque<(f64, Signal)> {
        let mut out = vec![];
        self.build_with(&mut |t, s| out.push((t, s)));
        out.sort_by(|a, b| a.0.total_cmp(&b.0));
        out.into()
    }
    fn build(&self) -> Story { self.build_with(&mut |_, _| {}) }
    fn build_with(&self, signal: &mut dyn FnMut(f64, Signal)) -> Story {
        if let Some((pen, flips)) = &self.given { let end = pen.last().map_or(START, |s| s.t) + 3.0; return Story { pen: pen.clone(), flips: flips.clone(), end, ..Story::default() }; }
        let (mut t, mut pen, mut flips, mut stalls, mut held, mut hold, mut strokes) = (START, vec![], vec![], vec![], vec![], None, 0);
        for act in &self.acts {
            match act {
                Act::Wait(ms) => t += ms / 1000.0,
                Act::Stall(ms) => hold = Some(ms / 1000.0),
                Act::Signal(s) => signal(t, s.clone()),
                Act::Tap(p) => { finger(signal, t, Some(*p)); t += 0.06; finger(signal, t, None); }
                Act::Swipe { a, b, ms, fling_ms } => {
                    let (n, way) = ((ms / 10.0).ceil() as i32, b.1 - a.1);
                    for i in 0..=n { finger(signal, t + i as f64 * 0.01, Some((a.0 + (b.0 - a.0) * i / n, a.1 + way * i / n))); }
                    let up = t + n as f64 * 0.01 + 0.005;
                    finger(signal, up, None);
                    let (speed, mut done, mut at) = (way as f64 / (ms / 1000.0), 0, t + 0.03);
                    while at < up + fling_ms / 1000.0 {
                        let after = (at - up).max(0.0);
                        let to = (way as f64 * ((at - t) * 1000.0 / ms).min(1.0) + speed * (after - after * after / (fling_ms / 500.0)).max(0.0)) as i32;
                        if to != done { flips.push(Flip { t: at, ops: vec![Op::Scroll { by: to - done }] }); done = to; }
                        at += 0.0167;
                    }
                    t = up + fling_ms / 1000.0;
                }
                Act::Paint { a, b, shade } => flips.push(Flip { t, ops: vec![Op::Fill { at: box_to_panel(*a, *b), shade: *shade }] }),
                Act::Stroke(s) => {
                    let p = to_panel(s.point(0.0));
                    pen.push(Sample { t, kind: Pen::Near, pressure: 0, x: p.0, y: p.1 });
                    t += 0.05;
                    if let Some(ms) = hold.take() { stalls.push((t + 0.1, t + 0.1 + ms)); }
                    let n = (s.ms / 1000.0 / SAMPLE_S).ceil().max(1.0) as usize;
                    let drawn: Vec<(f64, At)> = (0..=n).map(|i| (t + i as f64 * SAMPLE_S, to_panel(s.point(i as f64 / n as f64)))).collect();
                    for (i, (t, p)) in drawn.iter().enumerate() { pen.push(Sample { t: *t, pressure: (self.pressure)(i as f64 / n as f64).clamp(0,4096), kind: if i == 0 { Pen::Down } else { Pen::Move }, x: p.0, y: p.1 }); }
                    t = drawn[n].0 + 0.003;
                    let p = drawn[n].1;
                    pen.push(Sample { t, kind: Pen::Up, pressure: 0, x: p.0, y: p.1 });
                    pen.push(Sample { t: t + 0.05, kind: Pen::Away, pressure: 0, x: p.0, y: p.1 });
                    self.answer(&drawn, strokes % 2 == 0, &mut flips, &mut held);
                    if self.app.notes {   // Notes says which box its finished stroke is in
                        let (xs, ys) = (drawn.iter().map(|d| d.1 .0), drawn.iter().map(|d| d.1 .1));
                        let (l, r, a, b) = (xs.clone().min().unwrap() - 12, xs.max().unwrap() + 12, ys.clone().min().unwrap() - 12, ys.max().unwrap() + 12);
                        signal(flips.last().unwrap().t + 0.005, Signal::Dry(epd_engine::Rect { x: l.max(0) as u32, y: a.max(0) as u32, w: (r - l.max(0)) as u32, h: (b - a.max(0)) as u32 }.clip().unwrap()));
                    }
                    strokes += 1;
                    t += 0.06;
                }
            }
        }
        flips.sort_by(|a, b| a.t.total_cmp(&b.t));
        flips.dedup_by(|b, a| b.t - a.t < 0.005 && { a.ops.append(&mut b.ops); true });   // one picture of the compositor holds both
        {
            let mut slots: Vec<Flip> = vec![];
            for f in flips {
                match slots.last_mut() {
                    Some(last) if f.t <= last.t => last.ops.extend(f.ops),
                    last => { let t = last.map_or(f.t, |l| f.t.max(l.t + PICTURE_S)); slots.push(Flip { t, ..f }); }
                }
            }
            flips = slots;
        }
        Story { pen, flips, stalls, end: t, held }
    }
    /// The app's pictures of one stroke.
    fn answer(&self, drawn: &[(f64, At)], late_end: bool, flips: &mut Vec<Flip>, held: &mut Vec<(f64, f64)>) {
        let (App { tool, shade, width, .. }, pace) = (self.app.clone(), self.app.picture_ms.max(1.0) / 1000.0);
        let stroke_width = |i| self.width_curve.map_or(width, |curve| {
            let p = (self.pressure)(i as f64 / (drawn.len()-1).max(1) as f64);
            curve(p.clamp(0,4096)).clamp(1,25)
        });
        let (mut done, mut t, mut pictures) = (0, drawn[0].0 + self.app.delay_ms / 1000.0, 0);
        let lift = drawn.last().unwrap().0;
        // the end that comes late: the last seventh
        let late = if late_end && self.app.tail_ms > 0.0 { drawn.len() - drawn.len().div_ceil(7) } else { drawn.len() };
        if self.app.notes {   // the whole stroke at once, after the lift
            let ops = (0..drawn.len()).map(|i| Op::Line { a: drawn[i.max(1) - 1].1, b: drawn[i].1, width, shade }).collect();
            flips.push(Flip { t: drawn.last().unwrap().0 + self.app.delay_ms / 1000.0, ops });
            return;
        }
        let edges = |a: At, b: At, shade: u8| { let c = [(a.0, a.1), (b.0, a.1), (b.0, b.1), (a.0, b.1), (a.0, a.1)]; c.windows(2).map(|w| Op::Line { a: w[0], b: w[1], width, shade }).collect::<Vec<_>>() };
        while done < drawn.len() {
            let lag = (self.app.delay_ms + self.app.swing_ms * SWING[pictures % SWING.len()]) / 1000.0;
            pictures += 1;
            let mut upto = drawn.iter().rposition(|d| d.0 <= t - lag + 1e-9).map_or(0, |i| i + 1);
            if t < lift + self.app.tail_ms / 1000.0 { upto = upto.min(late); }
            if upto > done {
                let ops = match tool {
                    Tool::Ink => (done.max(1) - 1..upto).map(|i| Op::Line { a: drawn[i.max(1) - 1].1, b: drawn[i].1, width: stroke_width(i), shade }).collect(),
                    Tool::Rectangle => { let mut o = if done > 0 { edges(drawn[0].1, drawn[done - 1].1, 255) } else { vec![] }; o.extend(edges(drawn[0].1, drawn[upto - 1].1, shade)); o }
                    Tool::Scroll => vec![Op::Scroll { by: drawn[upto - 1].1 .0 - drawn[done.max(1) - 1].1 .0 }],
                };
                flips.push(Flip { t, ops });
                held.push((drawn[upto - 1].0, t));
                done = upto;
            }
            t += pace;
        }
    }

    /// Runs the story, then lets everything come to rest (3 s).
    pub fn run(&self) -> Run { self.run_seen(&[], &mut |_| {}).unwrap_or_else(|e| panic!("{}: {e}", self.name)) }
    /// The glass this long after the pen's last lift: what someone sees before any clean-up. Ink of the page in `ink`.
    pub fn glass_after_lift(&self, ms: f64) -> crate::report::Glass {
        let lift = self.build().pen.iter().rev().find(|s| s.kind == Pen::Up).expect("no stroke in this scene").t;
        let mut g = None;
        self.run_seen(&[(lift - START) * 1000.0 + ms], &mut |w| g = Some(crate::report::glass(w))).unwrap_or_else(|e| panic!("{}: {e}", self.name));
        g.unwrap()
    }
    /// As `run`, and `look` sees the tablet at each of the moments `stops` (ms from the start).
    pub fn run_seen(&self, stops: &[f64], look: &mut dyn FnMut(&World)) -> Result<Run, String> {
        self.run_inner(stops, look, self.mode.map(|mode| self.trace(mode)))
    }

    /// Measure black strokes on white, optionally running the read-only observer.
    pub fn trace_ink(&self, observe: bool) -> (Run, crate::adaptive::Trace) {
        let trace = self.trace(if observe { Mode::Observe } else { Mode::Baseline });
        let mut run = self.run_inner(&[], &mut |_| {}, Some(trace)).expect("valid scene settings");
        let trace = run.world.ink_trace.take().unwrap();
        (run, trace)
    }

    fn trace(&self, mode: Mode) -> Trace {
        Trace::new(mode, self.app.width, self.width_curve, self.app.tool == Tool::Ink && self.app.shade < 16)
    }

    fn run_inner(&self, stops: &[f64], look: &mut dyn FnMut(&World), trace: Option<crate::adaptive::Trace>) -> Result<Run, String> {
        let Story { pen, flips, stalls, end: last, held } = self.build();
        let mut w = World::new(&self.page, flips, pen.clone());
        w.ink_trace = trace;
        w.signals = self.signals();
        (w.copy_at, w.panel.celsius, w.stalls, w.notes, w.drawing_s) = (self.copy_at, self.celsius, stalls, self.app.notes, self.app.drawing_ms / 1000.0);
        let end = last + if self.given.is_some() { 0.0 } else { 3.0 };
        let stops: Vec<f64> = stops.iter().map(|ms| START + ms / 1000.0).collect();
        let counters = crate::host::run(&mut w, &self.conf, end, &stops, look)?;
        Ok(Run { name: self.name.clone(), pen, held, counters, world: w })
    }
}

/// What came of it.
pub struct Run { pub name: String, pub pen: Vec<Sample>, held: Vec<(f64, f64)>, pub counters: Vec<(&'static str, i64)>, pub world: World }

impl Run {
    pub fn updates(&self) -> &[Update] { &self.world.panel.updates }
    pub fn counter(&self, name: &str) -> i64 { self.counters.iter().find(|c| c.0 == name).unwrap_or_else(|| panic!("no counter {name:?}; there are {:?}", self.counters.iter().map(|c| c.0).collect::<Vec<_>>())).1 }
    /// Milliseconds from the start of the story.
    pub fn ms(t: f64) -> f64 { (t - START) * 1000.0 }
    /// Of each pen sample's ink, seconds from the picture that first held it to the return of its update; None: never sent.
    /// A pen that rests draws nothing more: the ink of all its samples there was held with that of the first one.
    pub fn waits(&self) -> Vec<Option<f64>> {
        let samples = || self.pen.iter().filter(|s| matches!(s.kind, Pen::Down | Pen::Move));
        let mut drew: Option<Sample> = None;
        let drawn: Vec<(f64, f64)> = samples().map(|s| { let d = *drew.insert(drew.filter(|d| s.kind == Pen::Move && (d.x, d.y) == (s.x, s.y)).unwrap_or(*s)); (s.t, d.t) }).collect();
        let held = |t: f64| { let drew = drawn.iter().find(|d| d.0 == t)?.1; Some(self.held.iter().find(|h| h.0 >= drew - 1e-6)?.1) };
        self.delays(Some(&held)).into_iter().zip(samples()).map(|(d, s)| Some(s.t + d? - held(s.t)?)).collect()
    }
    /// For each pen sample, seconds until the return of an update call that can hold its ink, which is when the tablet's own
    /// log (send_trace) notes it; None: there was none.
    /// `held` says when the app's picture first held a sample; without it the story knows.
    pub fn delays(&self, held: Option<&dyn Fn(f64) -> Option<f64>>) -> Vec<Option<f64>> {
        self.pen.iter().filter(|s| matches!(s.kind, Pen::Down | Pen::Move)).map(|s| {
            if self.world.notes { return self.updates().iter().find(|u| u.back >= s.t + 0.001 && u.at.has(s.x as usize, s.y as usize)).map(|u| u.back - s.t); }   // as the tablet's own log is read
            let up = match held { Some(f) => f(s.t)?, None => self.held.iter().find(|h| h.0 >= s.t - 1e-6)?.1 } - 1e-6;
            let ready = *self.world.finished.get(self.world.shown.iter().position(|v| *v >= up)?)?;
            self.updates().iter().find(|u| u.copied >= ready && u.at.has(s.x as usize, s.y as usize)).map(|u| u.back - s.t)
        }).collect()
    }
}

// SPDX-License-Identifier: AGPL-3.0-only
//! Simulator experiment for black strokes on white. Only the scorer sees the app's
//! original picture, the driver's copy and the panel. The observer sees the pen
//! and the active buffer at the beginning of an engine pass.
use crate::panel::{level, Panel, Rect, Why, H, W};
use crate::world::raster_line;
use std::collections::{HashMap, HashSet};
mod overlay;
use overlay::Overlay;
pub(crate) use overlay::Plan;

/// Simulated driver overlays. The Pen Demo device trial uses the engine path separately.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Baseline,
    Observe,
    Reconstruct,
    Pressure,
    Predict(u8),
}
impl Mode {
    fn draws(self) -> bool {
        !matches!(self, Self::Baseline | Self::Observe)
    }
}
use crate::world::{Pen, Sample};

fn index(x: i32, y: i32) -> Option<usize> {
    (x >= 0 && y >= 0 && x < W as i32 && y < H as i32).then(|| y as usize * W + x as usize)
}

fn black(px: &[u8], i: usize) -> bool {
    level(px[4 * i + 1]) == 0
}

/// First black pixel at the sample centre in each stage, in simulation seconds.
/// A point already covered when the pen arrives cannot establish a new mark.
#[derive(Debug, PartialEq)]
pub struct Coverage {
    pub time: f64,
    pub preexisting: bool,
    pub app: Option<f64>,
    pub copied: Option<f64>,
    pub glass: Option<f64>,
    /// First time the entire reference nib at this point was black.
    pub nib: Option<f64>,
    diameter: i32,
    i: usize,
}

pub use epd_engine::adaptive::Estimate;
use epd_engine::adaptive::{pressure_bin, Observer};

pub struct Trace {
    pub samples: Vec<Coverage>,
    pub estimates: Vec<Estimate>,
    observer: Option<Observer>,
    lost: usize,
    overlay: Overlay,
    device: bool,
    reference: Reference,
    pub score: Score,
    down: bool,
    strokes: Vec<usize>,
    recognized: usize,
    activated: usize,
    candidate_seen: bool,
    overlay_seen: bool,
}

impl Trace {
    pub(crate) fn new(mode: Mode, width: i32, curve: Option<fn(i32) -> i32>, ink: bool) -> Self {
        Self {
            samples: vec![],
            estimates: vec![],
            observer: (mode != Mode::Baseline).then(Observer::default),
            overlay: Overlay::new(mode),
            device: false,
            reference: Reference {
                width,
                curve,
                ink,
                last: None,
                pixels: HashSet::new(),
            },
            score: Score::default(),
            lost: 0,
            down: false,
            strokes: vec![],
            recognized: 0,
            activated: 0,
            candidate_seen: false,
            overlay_seen: false,
        }
    }

    pub(crate) fn enable_device_scoring(&mut self) -> Result<(), String> {
        if self.overlay.mode.draws() {
            return Err("select either adaptive_trial or a simulated ink overlay".into());
        }
        self.device = true;
        Ok(())
    }

    pub fn report(&self, run: &crate::Run) -> serde_json::Value {
        let latency = |get: fn(&Coverage) -> Option<f64>| {
            let values: Vec<_> = self
                .samples
                .iter()
                .filter(|s| !s.preexisting)
                .filter_map(|s| Some((get(s)? - s.time) * 1000.0))
                .collect();
            let quantile = |p| {
                (!values.is_empty())
                    .then(|| (crate::report::percentile(&values, p) * 10.0).round() / 10.0)
            };
            serde_json::json!({"median":quantile(0.5),"p90":quantile(0.9),"max":quantile(1.0),"samples":values.len()})
        };
        let score = &self.score;
        // Keep the endpoints separate from the median across all samples.
        let glass_wait = |p: &Coverage| p.glass.map(|g| ((g - p.time) * 10000.0).round() / 10.0);
        let first = self.estimates.iter().find(|e| e.candidate).and_then(|e| {
            let start = self
                .strokes
                .iter()
                .rev()
                .filter_map(|&i| self.samples.get(i))
                .find(|p| p.time <= e.through)?;
            Some(((e.time - start.time) * 10000.0).round() / 10.0)
        });
        let summary = run.summary();
        serde_json::json!({
            "mode": format!("{:?}",self.overlay.mode), "samples": self.samples.len(),
            "device_trial":self.device, "device_added_pixels":score.device_added_pixels,
            "device_sends":summary.counters.get("adaptive_sends"),
            "estimates": self.estimates.len(), "candidates":self.estimates.iter().filter(|e|e.candidate).count(),
            "first_candidate_ms":first, "strokes":self.strokes.len(), "recognized":self.observer.as_ref().map(|_| self.recognized),
            "abstained":self.observer.as_ref().map(|_|self.strokes.len().saturating_sub(self.recognized)), "activated":self.activated,
            "non_ink_activations": if self.reference.ink { 0 } else { self.activated },
            "peak_history": self.score.peak_history, "buffer_swaps":summary.swapped, "fallback":self.score.fallback,
            "already_dark":self.samples.iter().filter(|p| p.preexisting).count(),
            "app_ms":latency(|s|s.app), "copy_ms":latency(|s|s.copied), "glass_ms":latency(|s|s.glass),
            "nib_ms":latency(|s|s.nib),
            "first_sample_glass_ms":self.samples.first().and_then(glass_wait),
            "last_sample_glass_ms":self.samples.last().and_then(glass_wait),
            "missing_samples": self.samples.iter().filter(|p| !p.preexisting && p.glass.is_none()).count(),
            "copied_before_app":self.samples.iter().filter(|s| matches!((s.copied,s.app),(Some(a),Some(b)) if a<b)).count(),
            "overlays":score.overlays, "repairs":score.repairs, "peak_mask":score.peak_mask,
            "predicted_pixels":score.predicted_pixels, "outside_reference":score.outside_reference,
            "peak_visible_error":score.peak_visible_error, "error_pixel_ms":score.error_pixel_ms,
            "longest_error_ms":score.longest_error_ms, "updates":summary.updates, "flashes":summary.flashes,
            "area":run.updates().iter().map(|u|u.at.w*u.at.h).sum::<usize>(), "final_glass":summary.glass,
        })
    }

    pub(crate) fn frame(&self, map: impl Fn((i32, i32)) -> (i32, i32)) -> serde_json::Value {
        let observer = self.observer.as_ref();
        let current = &self.samples[self.strokes.last().copied().unwrap_or(0)..];
        let pen = current
            .last()
            .filter(|_| self.down)
            .map(|p| map(((p.i % W) as i32, (p.i / W) as i32)));
        let state = match observer {
            None => "Baseline",
            Some(o) if !o.active => o.reason,
            Some(o) if o.width.is_none() => "Waiting for a continuous mark",
            Some(_) if !self.overlay.mode.draws() => "Observing only",
            Some(_) if self.overlay.pending() => "Reconstructing",
            _ => "Waiting for consistent width",
        };
        let history: Vec<_> = current
            .iter()
            .map(|p| map(((p.i % W) as i32, (p.i / W) as i32)))
            .collect();
        serde_json::json!({"state":state, "pen":pen, "history":history, "path":self.score.path.iter().copied().map(&map).collect::<Vec<_>>(),
            "width":observer.and_then(|o| o.width), "tip":self.score.tip.map(map)})
    }

    pub(crate) fn pen(&mut self, s: Sample, picture: &[u8]) {
        self.down = matches!(s.kind, Pen::Down | Pen::Move);
        if s.kind == Pen::Down {
            self.strokes.push(self.samples.len());
            self.candidate_seen = false;
            self.overlay_seen = false;
        }
        if self.overlay.mode.draws() || self.device {
            self.reference.sample(s);
        }
        if let Some(observer) = &mut self.observer {
            if s.kind != Pen::Up || !self.overlay_seen || !observer.lift(s.t) {
                observer.pen(s);
            }
            self.score.peak_history = self.score.peak_history.max(observer.path.len());
        }
        if !matches!(s.kind, Pen::Down | Pen::Move) {
            return;
        }
        if let Some(i) = index(s.x, s.y) {
            self.samples.push(Coverage {
                time: s.t,
                i,
                preexisting: black(picture, i),
                app: None,
                copied: None,
                glass: None,
                nib: None,
                diameter: if self.reference.ink {
                    self.reference.diameter(s)
                } else {
                    0
                },
            });
        }
    }

    pub(crate) fn observe(&mut self, now: f64, buffer: &[u8], lost: usize, eligible: bool) {
        if let Some(observer) = &mut self.observer {
            if !eligible || lost != self.lost {
                observer.stop();
                observer.reason = if !eligible {
                    "App ineligible"
                } else {
                    "Input lost"
                };
                self.score.fallback = Some(observer.reason);
                self.overlay.cancel(now);
            }
            self.lost = lost;
            if observer.expired(now) {
                observer.stop();
            }
            let active = observer.active;
            if let Some(estimate) = observer.inspect(now, |i| level(buffer[4 * i + 1]), true) {
                if estimate.candidate && !self.candidate_seen {
                    self.recognized += 1;
                    self.candidate_seen = true;
                }
                self.overlay.consider(&estimate, observer);
                self.estimates.push(estimate);
            }
            if active && !observer.active {
                self.score.fallback = Some(observer.reason);
                self.overlay.cancel(now);
            }
        }
    }

    pub(crate) fn prepare(&mut self, time: f64, at: Rect, why: Why) -> Option<Plan> {
        self.overlay.prepare(time, at, why, self.observer.as_ref()?)
    }

    pub(crate) fn repair(&self, now: f64) -> Option<Rect> {
        self.overlay.repair(now)
    }

    pub(crate) fn accept(&mut self, time: f64, plan: Option<&Plan>) {
        if let Some(plan) = plan {
            if !plan.mask.is_empty() && !self.overlay_seen {
                self.activated += 1;
                self.overlay_seen = true;
            }
            if let Some(o) = &mut self.observer {
                if o.lifted() {
                    o.stop();
                }
            }
            self.overlay.accept(time, plan);
            self.score.record(plan, &self.reference.pixels);
        }
    }

    pub(crate) fn picture(&mut self, time: f64, px: &[u8]) {
        for p in &mut self.samples {
            if !p.preexisting && p.app.is_none() && black(px, p.i) {
                p.app = Some(time);
            }
        }
    }

    // Unlike the ideal overlay, the engine trial paints into the actual
    // buffer. Score exactly what the driver received, even after a swap.
    pub(crate) fn device_copy(&mut self, at: Rect, app: &[u8], buffer: &[u8]) {
        if !self.device {
            return;
        }
        let mut added = 0;
        for y in at.y..at.y + at.h {
            for x in at.x..at.x + at.w {
                let i = y * W + x;
                if level(app[4 * i + 1]) == 15 && black(buffer, i) {
                    self.score.check_pixel(i, &self.reference.pixels);
                    added += 1;
                }
            }
        }
        if added > 0 && !self.overlay_seen {
            self.activated += 1;
            self.overlay_seen = true;
        }
        self.score.device_added_pixels += added;
        self.score.peak_mask = self.score.peak_mask.max(added);
    }

    pub(crate) fn copy(&mut self, time: f64, at: Rect, luma: impl Fn(usize) -> u8) {
        for p in &mut self.samples {
            if !p.preexisting
                && p.copied.is_none()
                && at.has(p.i % W, p.i / W)
                && level(luma(p.i)) == 0
            {
                p.copied = Some(time);
            }
        }
    }

    pub(crate) fn elapsed(&mut self, now: f64) {
        self.score.advance(now);
    }

    pub(crate) fn glass(&mut self, panel: &Panel, now: f64) {
        self.score.settle(panel, now, &self.reference.pixels);
        for p in &mut self.samples {
            if p.preexisting || p.nib.is_some() || panel.glass[p.i] != 0 {
                continue;
            }
            if let Some(n) = panel.landed_at(p.i).checked_sub(1) {
                let done = panel.updates[n as usize].done;
                // A correct prediction already on the glass costs zero wait.
                p.glass.get_or_insert(done.max(p.time));
                if p.diameter > 0 {
                    let center = ((p.i % W) as i32, (p.i / W) as i32);
                    let mut filled = true;
                    raster_line(center, center, p.diameter, |x, y| {
                        if let Some(i) = index(x, y) {
                            filled &= panel.glass[i] == 0;
                        }
                    });
                    if filled {
                        p.nib = Some(now.max(p.time));
                    }
                }
            }
        }
    }
}

// Only the scorer gets the synthetic brush curve. Its mask advances with the pen,
// independently of the compositor, and is never passed to the observer.
struct Reference {
    width: i32,
    curve: Option<fn(i32) -> i32>,
    ink: bool,
    last: Option<Sample>,
    pixels: HashSet<usize>,
}

impl Reference {
    fn diameter(&self, s: Sample) -> i32 {
        self.curve
            .map_or(self.width, |f| f(s.pressure).clamp(1, 25))
    }

    fn sample(&mut self, s: Sample) {
        if !self.ink || !matches!(s.kind, Pen::Down | Pen::Move) {
            self.last = None;
            return;
        }
        let a = self.last.replace(s).unwrap_or(s);
        let w = self.diameter(s);
        raster_line((a.x, a.y), (s.x, s.y), w, |x, y| {
            if let Some(i) = index(x, y) {
                self.pixels.insert(i);
            }
        });
    }
}

#[derive(Default)]
pub struct Score {
    pub overlays: usize,
    pub repairs: usize,
    pub predicted_pixels: usize,
    pub peak_mask: usize,
    pub peak_history: usize,
    pub fallback: Option<&'static str>,
    pub outside_reference: usize,
    pub device_added_pixels: usize,
    pub peak_visible_error: usize,
    pub error_pixel_ms: f64,
    pub longest_error_ms: f64,
    pub tip: Option<(i32, i32)>,
    path: Vec<(i32, i32)>,
    check: HashSet<usize>,
    visible: HashMap<usize, f64>,
    checked_at: f64,
}

impl Score {
    fn record(&mut self, plan: &Plan, reference: &HashSet<usize>) {
        self.tip = plan.tip;
        self.path.clone_from(&plan.path);
        if plan.mask.is_empty() {
            self.repairs += 1;
            return;
        }
        self.overlays += 1;
        self.peak_mask = self.peak_mask.max(plan.mask.len());
        self.predicted_pixels += plan.predicted;
        for &i in &plan.mask {
            self.check_pixel(i, reference);
        }
    }

    fn check_pixel(&mut self, i: usize, reference: &HashSet<usize>) {
        if !reference.contains(&i) {
            self.outside_reference += 1;
            self.check.insert(i);
        }
    }

    fn advance(&mut self, now: f64) {
        self.error_pixel_ms +=
            self.visible.len() as f64 * (now - self.checked_at).max(0.0) * 1000.0;
        self.checked_at = self.checked_at.max(now);
    }

    // Only a landing or pen movement can change which excess pixels are visible.
    fn settle(&mut self, panel: &Panel, now: f64, reference: &HashSet<usize>) {
        self.advance(now);
        for &i in &self.check {
            if !reference.contains(&i) && panel.glass[i] == 0 {
                self.visible.entry(i).or_insert(now);
            } else if let Some(start) = self.visible.remove(&i) {
                self.longest_error_ms = self.longest_error_ms.max((now - start) * 1000.0);
            }
        }
        self.peak_visible_error = self.peak_visible_error.max(self.visible.len());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repair_retries_after_refusal_and_swap_and_uses_the_new_page() {
        use crate::world::{Flip, Op, World};
        let at = Rect {
            x: 10,
            y: 10,
            w: 1,
            h: 1,
        };
        let i = at.y * W + at.x;
        let mut world = World::new(
            &[],
            vec![Flip {
                t: 1.355,
                ops: vec![Op::Fill { at, shade: 136 }],
            }],
            vec![],
        );
        let mut trace = Trace::new(Mode::Reconstruct, 5, None, true);
        trace.accept(
            1.0,
            Some(&Plan {
                area: at,
                mask: HashSet::from([i]),
                path: vec![],
                predicted: 0,
                tip: None,
            }),
        );
        world.ink_trace = Some(trace);
        world.advance(1.351);
        assert!(!world.update(Rect { w: 0, ..at }, 2, false, Why::Repair));
        assert_eq!(world.ink_trace().unwrap().repair(world.now), Some(at));
        world.repair_ink();
        assert!(world.panel.updates.last().unwrap().swapped);
        assert_eq!(world.ink_trace().unwrap().repair(world.now), Some(at));
        world.repair_ink();
        world.advance(2.5);
        assert_eq!(world.panel.glass[i], level(136));
        assert_eq!(world.ink_trace().unwrap().repair(world.now), None);
    }

    #[test]
    fn short_lived_ink_is_counted_even_if_the_engine_sleeps_through_it() {
        let s = Sample {
            t: 1.0,
            x: 1,
            y: 1,
            pressure: 2000,
            kind: Pen::Down,
        };
        let mut world = crate::world::World::new(&[], vec![], vec![s]);
        let at = Rect {
            x: 1,
            y: 1,
            w: 1,
            h: 1,
        };
        world.ink_trace = Some(Trace::new(Mode::Baseline, 5, None, true));
        let black = world
            .panel
            .update(1.0, 1.0, at, 1, false, Why::Pen, false, |_, _| 0)
            .done;
        world
            .panel
            .update(1.1, 1.1, at, 1, false, Why::Pen, false, |_, _| 255);
        world.advance(2.0);
        assert_eq!(world.panel.glass[W + 1], 15);
        assert_eq!(world.ink_trace().unwrap().samples[0].glass, Some(black));
    }

    #[test]
    fn blank_copy_cannot_count_as_ink() {
        let mut trace = Trace::new(Mode::Baseline, 5, None, true);
        let pen = Sample {
            t: 1.0,
            x: 0,
            y: 0,
            kind: Pen::Down,
            pressure: 2000,
        };
        let at = Rect {
            x: 0,
            y: 0,
            w: 1,
            h: 1,
        };
        trace.pen(pen, &[255; 4]);
        trace.picture(1.01, &[0; 4]);
        trace.copy(1.02, at, |_| 255);
        assert_eq!(trace.samples[0].copied, None);
        trace.copy(1.03, at, |_| 0);
        assert_eq!(trace.samples[0].copied, Some(1.03));
    }
}

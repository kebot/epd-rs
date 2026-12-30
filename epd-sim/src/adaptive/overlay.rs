// SPDX-License-Identifier: AGPL-3.0-only
//! A plan lives for one driver call. The app keeps ownership of both buffers.
use super::{index, pressure_bin, raster_line, Estimate, Mode, Observer, Rect, Sample, Why, W};
use std::collections::HashSet;

pub(crate) struct Plan {
    pub area: Rect,
    pub mask: HashSet<usize>,
    pub predicted: usize,
    pub tip: Option<(i32, i32)>,
    pub path: Vec<(i32, i32)>,
}

impl Plan {
    fn add(&mut self, a: Sample, b: Sample, width: usize) {
        raster_line((a.x, a.y), (b.x, b.y), width as i32, |x, y| {
            if let Some(i) = index(x, y) {
                self.area = self.area.with(Rect {
                    x: i % W,
                    y: i / W,
                    w: 1,
                    h: 1,
                });
                self.mask.insert(i);
            }
        });
    }
}

pub(super) struct Overlay {
    pub mode: Mode,
    confirmed: Option<f64>,
    dirty: Option<Rect>,
    expires: f64,
}

impl Overlay {
    pub fn new(mode: Mode) -> Self {
        Self {
            mode,
            confirmed: None,
            dirty: None,
            expires: 0.0,
        }
    }

    pub fn consider(&mut self, e: &Estimate, observer: &Observer) {
        if !self.mode.draws() {
            return;
        }
        if e.candidate && observer.path.len() > 1 {
            self.confirmed = Some(e.through);
        } else {
            self.cancel(e.time);
        }
    }

    pub fn cancel(&mut self, now: f64) {
        self.confirmed = None;
        self.expires = self.expires.min(now);
    }

    pub fn pending(&self) -> bool {
        self.dirty.is_some()
    }

    pub fn repair(&self, now: f64) -> Option<Rect> {
        self.dirty.filter(|_| now >= self.expires)
    }

    pub fn prepare(&self, now: f64, at: Rect, why: Why, observer: &Observer) -> Option<Plan> {
        let mut plan = Plan {
            area: at,
            mask: HashSet::new(),
            predicted: 0,
            tip: None,
            path: vec![],
        };
        if why == Why::Repair && self.repair(now) == Some(at) {
            return Some(plan);
        }
        if why != Why::Pen || !self.mode.draws() || observer.expired(now) {
            return None;
        }
        let path = observer.pending();
        let first = path.first()?;
        if self.confirmed != Some(first.t) || now - first.t > 0.350 || path.len() < 2 {
            return None;
        }
        // Bound both the distance and the cost of expanding a partial update.
        plan.path = path.iter().map(|p| (p.x, p.y)).collect();
        let mut length = 0.0;
        let fallback = observer.width?;
        let width = |p| {
            if self.mode == Mode::Pressure {
                match observer.widths[pressure_bin(p)] {
                    (learned, 3..) => learned,
                    _ => fallback,
                }
            } else {
                fallback
            }
        };
        for pair in path.windows(2) {
            let (a, b) = (pair[0], pair[1]);
            let d = f64::from(b.x - a.x).hypot(f64::from(b.y - a.y));
            length += d;
            if d > 32.0 || length > 600.0 {
                return None;
            }
            plan.add(a, b, width(b));
        }
        if let (Mode::Predict(ms), true) = (self.mode, observer.can_predict()) {
            if let Some(end) = predict(path, ms, now) {
                let before = plan.mask.len();
                plan.add(*path.last()?, end, fallback);
                plan.predicted = plan.mask.len() - before;
                plan.tip = Some((end.x, end.y));
            }
        }
        if let Some(dirty) = self.dirty {
            plan.area = plan.area.with(dirty);
        }
        if plan.area.w * plan.area.h > 256 * 1024 {
            return None;
        }
        Some(plan)
    }

    pub fn accept(&mut self, now: f64, plan: &Plan) {
        // Only a successful copy retires the previous footprint. A swap or
        // refusal leaves it pending for a fresh read of the current buffer.
        self.dirty = plan
            .mask
            .iter()
            .map(|&i| Rect {
                x: i % W,
                y: i / W,
                w: 1,
                h: 1,
            })
            .reduce(Rect::with);
        self.expires = now + 0.350;
    }
}

fn predict(path: &[Sample], ms: u8, now: f64) -> Option<Sample> {
    let [.., a, b, c] = path else { return None };
    let dt = c.t - b.t;
    if !(0.0015..=0.030).contains(&dt)
        || ms == 0
        || now - c.t > 0.008
        || c.pressure < b.pressure / 2
    {
        return None;
    }
    let (dx, dy) = (c.x - b.x, c.y - b.y);
    if (b.x - a.x) * dx + (b.y - a.y) * dy <= 0 {
        return None;
    }
    let speed = f64::from(dx).hypot(f64::from(dy)) / dt;
    if speed < 120.0 {
        return None;
    }
    let k = (f64::from(ms) / 1000.0).min(18.0 / speed) / dt;
    let x = c.x + (f64::from(dx) * k) as i32;
    let y = c.y + (f64::from(dy) * k) as i32;
    index(x, y)?;
    Some(Sample { x, y, ..*c })
}

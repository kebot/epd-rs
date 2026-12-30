// SPDX-License-Identifier: AGPL-3.0-only
//! Recognize a delayed black stroke from the pen and the pixels already drawn.
//! The caller decides where a temporary overlay is allowed.
use std::collections::HashSet;
const W: usize = crate::W as usize;
const H: usize = crate::H as usize;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Pen {
    Near,
    Down,
    Move,
    Up,
    Away,
}
#[derive(Clone, Copy, Debug)]
pub struct Sample {
    pub t: f64,
    pub kind: Pen,
    pub x: i32,
    pub y: i32,
    pub pressure: i32,
}

#[derive(Debug, PartialEq)]
pub struct Estimate {
    pub time: f64,
    pub through: f64,
    pub width: usize,
    /// A consistent advance, or a bounded first match on a continuous line.
    pub candidate: bool,
}

pub fn pressure_bin(s: Sample) -> usize {
    (s.pressure.clamp(0, 4095) / 512) as usize
}

fn index(x: i32, y: i32) -> Option<usize> {
    (x >= 0 && y >= 0 && x < W as i32 && y < H as i32).then(|| y as usize * W + x as usize)
}

pub fn raster_line(a: (i32, i32), b: (i32, i32), width: i32, mut mark: impl FnMut(i32, i32)) {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    // Axis-aligned segments are a row of overlapping discs. Emit their
    // union once per pixel, retaining exactly the original round caps.
    if width > 0 && (dx == 0 || dy == 0) {
        let vertical = dx == 0;
        let (start, end, cross) = if vertical {
            (a.1.min(b.1), a.1.max(b.1), a.0)
        } else {
            (a.0.min(b.0), a.0.max(b.0), a.1)
        };
        let radius = width / 2;
        for offset in -radius..=radius {
            let squared = (i64::from(width).pow(2) / 4 - i64::from(offset).pow(2)) as u64;
            let cap = squared.isqrt() as i32;
            for k in start - cap..=end + cap {
                if vertical {
                    mark(cross + offset, k);
                } else {
                    mark(k, cross + offset);
                }
            }
        }
        return;
    }
    let n = dx.abs().max(dy.abs()).max(1);
    let r = width as f64 / 2.0;
    let k = r.ceil() as i32;
    for i in 0..=n {
        let (cx, cy) = (a.0 + dx * i / n, a.1 + dy * i / n);
        for y in -k..=k {
            for x in -k..=k {
                if ((x * x + y * y) as f64) <= r * r {
                    mark(cx + x, cy + y);
                }
            }
        }
    }
}

// A row of isolated dots can match every sampled centre. For a first-frame
// decision require a filled centreline and forward motion across the run.
fn continuous(points: &[Sample], pixel: impl Fn(usize) -> u8) -> bool {
    let (a, b) = (points[0], points[points.len() - 1]);
    let (dx, dy) = (b.x - a.x, b.y - a.y);
    if dx * dx + dy * dy < 16 * 16 {
        return false;
    }
    points.windows(2).all(|pair| {
        let (p, q) = (pair[0], pair[1]);
        let (x, y) = (q.x - p.x, q.y - p.y);
        let len = x.abs().max(y.abs());
        len <= 12
            && x * dx + y * dy > 0
            && (1..len)
                .all(|k| index(p.x + x * k / len, p.y + y * k / len).is_some_and(|i| pixel(i) == 0))
    })
}

// Keep only the unconfirmed path and the last confirmed point. At 3.1 ms per
// sample the cap covers about 790 ms. Abstain on overflow instead of guessing.
const LIMIT: usize = 256;

#[derive(Default)]
pub struct Observer {
    pub path: Vec<Sample>,
    checked: usize,
    provisional: bool,
    lifted_at: Option<f64>,
    pub active: bool,
    pub reason: &'static str,
    anchor: Option<Sample>,
    absent: Option<f64>,
    pub width: Option<usize>,
    pub widths: [(usize, u8); 8],
    // Sparse background probes outside the path. Large unrelated changes
    // are a reason to stop, even if a few points still match the old ink.
    background: Vec<(usize, usize, u8)>,
    visited: HashSet<(usize, usize)>,
    last_scan: f64,
}

impl Observer {
    /// A strong first picture can cover a short part of the observed path.
    /// Wait for a second picture before projecting past the pen.
    pub fn can_predict(&self) -> bool {
        self.active && self.width.is_some() && !self.provisional && !self.lifted()
    }

    // One ordinary pen update can still carry the recorded end of a stroke.
    // Never extrapolate it, and don't wait across a new stroke or a stall.
    pub fn lift(&mut self, now: f64) -> bool {
        let (Some(width), Some(last)) = (self.width, self.path.last()) else {
            return false;
        };
        if !self.active
            || self.provisional
            || self.lifted()
            || self
                .widths
                .iter()
                .any(|&(w, n)| n >= 3 && w.abs_diff(width) > 1)
            || self.path.len() < 2
            || !(0.0..=0.020).contains(&(now - last.t))
        {
            return false;
        }
        self.lifted_at = Some(now);
        true
    }
    pub fn lifted(&self) -> bool {
        self.lifted_at.is_some()
    }
    pub fn expired(&self, now: f64) -> bool {
        self.lifted_at.is_some_and(|t| now - t > 0.040)
    }

    pub fn pending(&self) -> &[Sample] {
        if !self.active || self.absent.is_some() {
            return &[];
        }
        if !self.provisional || self.path.is_empty() {
            return &self.path;
        }
        let mut length = 0.0;
        let mut count = 1;
        for pair in self.path.windows(2) {
            let (a, b) = (pair[0], pair[1]);
            length += f64::from(b.x - a.x).hypot(f64::from(b.y - a.y));
            if b.t - self.path[0].t > 0.050 || length > 64.0 {
                break;
            }
            count += 1;
        }
        &self.path[..count]
    }

    // The retained anchor is already black. Only a centre seen white in a
    // previous pass can provide evidence of fresh ink on this picture.
    pub(crate) fn waiting_point(&self) -> Option<usize> {
        let start = usize::from(self.anchor.is_some());
        if self.checked <= start {
            return None;
        }
        let p = self.path[start];
        index(p.x, p.y)
    }

    pub(crate) fn ready(&self) -> bool {
        self.active && self.absent.is_none() && self.checked == self.path.len()
    }
    pub(crate) fn unchecked(&self) -> &[Sample] {
        &self.path[self.checked..]
    }

    pub(crate) fn bounds(&self, count: usize) -> Option<crate::Rect> {
        self.path
            .iter()
            .take(count)
            .chain(self.anchor.iter())
            .filter_map(|s| crate::area::around((s.x, s.y), (s.x, s.y), 8))
            .reduce(crate::area::union)
    }

    // Retain the pending pen path across a buffer swap, but a width measured
    // on that buffer cannot corroborate the next observation.
    pub(crate) fn invalidate_width(&mut self) {
        self.width = None;
        self.widths = [(0, 0); 8];
        self.provisional = false;
    }

    pub fn stop(&mut self) {
        self.path.clear();
        self.checked = 0;
        self.lifted_at = None;
        self.active = false;
        self.anchor = None;
        self.absent = None;
        self.reason = "Pen up";
        self.invalidate_width();
        self.background.clear();
        self.visited.clear();
        self.last_scan = 0.0;
    }

    pub fn pen(&mut self, s: Sample) {
        match s.kind {
            Pen::Down => {
                self.stop();
                self.active = true;
            }
            Pen::Move if self.active => {}
            _ => return self.stop(),
        }
        if self.path.len() == LIMIT || index(s.x, s.y).is_none() {
            return self.stop();
        }
        if let Some(i) = index(s.x, s.y) {
            self.visited.insert((i % W / 32, i / W / 32));
        }
        self.path.push(s);
    }

    // New samples must be white before we accept them as evidence of new ink.
    pub(crate) fn check_paper(&mut self, pixel: impl Fn(usize) -> u8) -> bool {
        if self
            .unchecked()
            .iter()
            .any(|p| index(p.x, p.y).is_none_or(|i| pixel(i) != 15))
        {
            self.stop();
            self.reason = "Existing ink or crossing";
            return false;
        }
        self.checked = self.path.len();
        true
    }

    pub fn inspect(
        &mut self,
        time: f64,
        pixel: impl Fn(usize) -> u8,
        scan_page: bool,
    ) -> Option<Estimate> {
        self.inspect_prefix(time, pixel, scan_page, self.path.len())
    }

    pub(crate) fn inspect_prefix(
        &mut self,
        time: f64,
        pixel: impl Fn(usize) -> u8,
        scan_page: bool,
        count: usize,
    ) -> Option<Estimate> {
        if !self.active {
            return None;
        }
        if scan_page && self.background.is_empty() {
            for y in (16..H).step_by(32) {
                for x in (16..W).step_by(32) {
                    self.background.push((x, y, pixel(y * W + x)));
                }
            }
            self.last_scan = time;
        } else if scan_page && time - self.last_scan >= 0.020 {
            self.last_scan = time;
            let changed = self
                .background
                .iter()
                .filter(|&&(x, y, v)| {
                    let different = pixel(y * W + x).abs_diff(v) >= 4;
                    different && !self.visited.contains(&(x / 32, y / 32))
                })
                .take(4)
                .count();
            if changed == 4 {
                self.stop();
                self.reason = "Page changed away from the pen";
                return None;
            }
        }
        // A newly selected buffer may still hold the previous picture.
        // Tolerate that briefly, but stop if confirmed ink stays erased.
        if let Some(anchor) = self.anchor {
            if pixel(index(anchor.x, anchor.y)?) != 0 {
                if time - *self.absent.get_or_insert(time) > 0.040 {
                    self.stop();
                    self.reason = "Confirmed ink disappeared";
                }
                return None;
            }
            self.absent = None;
        }
        if !self.check_paper(&pixel) {
            return None;
        }
        // Require an unbroken run of dark sample centres from the last match.
        // A rectangle's far corner can track the tip even when its interior is blank.
        let n = self
            .path
            .iter()
            .take(count)
            .take_while(|p| index(p.x, p.y).is_some_and(|i| pixel(i) == 0))
            .count();
        if n < 3 {
            return None;
        }
        // Each side is bounded by the six-pixel guard below.
        let mut counts = [0usize; 12];
        let mut count = 0;
        let (mut narrow, mut wide) = (usize::MAX, 0);
        for points in self.path[..n].windows(3) {
            let (a, b, c) = (points[0], points[1], points[2]);
            let dx = f64::from(c.x - a.x);
            let dy = f64::from(c.y - a.y);
            let len = dx.hypot(dy);
            if len < 2.0 {
                continue;
            }
            // Measure across the stroke. Stop at white and reject broad fills.
            let mut width = 1;
            for side in [-1.0, 1.0] {
                for distance in 1..=6 {
                    let k = side * f64::from(distance) / len;
                    let i = index(b.x - (dy * k).round() as i32, b.y + (dx * k).round() as i32)?;
                    if pixel(i) != 0 {
                        break;
                    }
                    if distance == 6 {
                        self.stop();
                        self.reason = "Mark too wide";
                        return None;
                    }
                    width += 1;
                }
            }
            // Rounded perpendicular offsets can hit the same dark pixel
            // twice on diagonals. A round nib must fit *all* pixels within
            // its radius. Bound the estimate by the nearest white pixel.
            if width >= 4 && dx != 0.0 && dy != 0.0 {
                let r = (width / 2) as i32;
                for y in -r..=r {
                    for x in -r..=r {
                        let d = (4 * (x * x + y * y)) as usize;
                        if d <= width * width && pixel(index(b.x + x, b.y + y)?) != 0 {
                            width = d.saturating_sub(1).isqrt().max(1);
                        }
                    }
                }
            }
            counts[width] += 1;
            count += 1;
            narrow = narrow.min(width);
            wide = wide.max(width);
            let bin = &mut self.widths[pressure_bin(b)];
            *bin = if bin.0 == width {
                (width, bin.1.saturating_add(1))
            } else {
                (width, 1)
            };
        }
        let mut total = 0;
        let width = counts.iter().position(|&n| {
            total += n;
            total > count / 2
        })?;
        self.provisional = self.width.is_none()
            && count >= 3
            && narrow >= 2
            && wide <= 7
            && wide - narrow <= 1
            && continuous(&self.path[..n], pixel);
        let candidate = self.provisional || self.width.is_some_and(|w| w.abs_diff(width) <= 1);
        self.anchor = Some(self.path[n - 2]);
        self.width = Some(width);
        self.checked -= n - 1;
        self.path.drain(..n - 1);
        Some(Estimate {
            time,
            through: self.path[0].t,
            width,
            candidate,
        })
    }
}

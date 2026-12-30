// SPDX-License-Identifier: AGPL-3.0-only
//! Opt-in reconstruction trial. Unlike the simulator's ideal overlay, this has
//! to go through the ordinary buffer preparation, submission and undo path.
use crate::adaptive::{pressure_bin, raster_line, Observer, Pen, Sample};
use crate::area::{around, union, Region};
use crate::engine::TrialMode;
use crate::host::{BufferId, Host, Sent, Why};
use crate::{Picture, Rect, Request, W};

const MAX_PIXELS: u32 = 65_536;
// Track only temporary pixels in narrow strips, independently of the
// larger rectangle the application had to send.
const BAND: u32 = 256;
type Repairs = [Region; crate::H.div_ceil(BAND) as usize];
// Just over two frames at 40 Hz, enough to see the next advance.
const LOOK_AHEAD: usize = 24;

#[derive(Default)]
pub(crate) struct Trial {
    pub mode: TrialMode,
    previewed: Option<Sample>,
    start_at: Option<f64>,
    pub sends: i64,
    observer: Observer,
    confirmed_at: Option<f64>,
    // A quick tap can end before the app swaps its first buffer. Keep one
    // white centre for detecting that swap, never for reconstructing ink.
    waiting: Option<(usize, f64)>,
    dirty: Repairs,
    next_read: f64,
    repair_at: f64,
}

impl Trial {
    pub fn stop(&mut self) {
        self.observer.stop();
        self.confirmed_at = None;
        self.waiting = None;
        self.previewed = None;
        self.start_at = None;
    }

    fn has_evidence(&self, t: f64) -> bool {
        self.confirmed_at.is_some_and(|last| t - last <= 0.075)
    }

    pub fn lift(&mut self, t: f64) {
        let waiting = self
            .observer
            .waiting_point()
            .filter(|_| self.observer.width.is_none())
            .map(|i| (i, t));
        if !self.has_evidence(t) || !self.observer.lift(t) {
            self.stop();
            self.waiting = waiting;
        }
    }

    pub fn point(&mut self, s: Sample) {
        // Pen Demo's toolbar is at the top of the upright page (panel X).
        if s.x < 160 {
            self.stop();
            return;
        }
        if s.kind == Pen::Down {
            self.confirmed_at = None;
            self.waiting = None;
        }
        self.observer.pen(s);
    }

    pub fn late_mark(&mut self, host: &mut dyn Host) -> Option<BufferId> {
        // Try only the first buffer after lift. On a later buffer an
        // earlier mark might still be visible before the GPU draws.
        let (i, t) = self.waiting.take()?;
        if host.now() - t > 0.300 {
            return None;
        }
        let buffer = host.on_screen()?;
        let (x, y) = (i as u32 % W, i as u32 / W);
        let mut black = false;
        host.read(buffer, Rect { x, y, w: 1, h: 1 }, &mut |p| {
            black = p.luma(x, y) < 16
        });
        if !black || host.on_screen() != Some(buffer) {
            return None;
        }
        Some(buffer)
    }

    /// Return the stable buffer where a previously white point first acquired ink.
    pub fn observe(&mut self, host: &mut dyn Host, sending: bool) -> Option<BufferId> {
        if !self.observer.active || self.observer.path.is_empty() {
            return None;
        }
        let t = host.now();
        if self.observer.expired(t) {
            self.stop();
            return None;
        }
        if t < self.next_read && !sending {
            return None;
        }
        self.next_read = t + 0.0015;
        let Some(buffer) = host.on_screen() else {
            self.stop();
            return None;
        };
        // A diagonal can have a large empty bounding box. The app advances
        // from the start of the pending path. Only new samples at the other
        // end need a separate white-paper check.
        let waiting = self.observer.waiting_point();
        // One read for ordinary strokes. Splitting on sample count alone
        // doubles accesses on straight lines and races compositor swaps.
        let mut count = self.observer.path.len();
        let mut area = self.observer.bounds(count)?;
        if area.w * area.h > MAX_PIXELS {
            count = count.min(LOOK_AHEAD);
            area = self.observer.bounds(count)?;
        }
        // A very fast diagonal can span more than one read budget even
        // in 24 samples. Inspect a shorter prefix before giving up.
        while area.w * area.h > MAX_PIXELS && count > 3 {
            count = (count / 2).max(3);
            area = self.observer.bounds(count)?;
        }
        if area.w * area.h > MAX_PIXELS {
            self.stop();
            return None;
        }
        if self.observer.path.len() > count {
            let fresh = self
                .observer
                .unchecked()
                .iter()
                .filter_map(|s| around((s.x, s.y), (s.x, s.y), 0))
                .reduce(union);
            if let Some(r) = fresh {
                if r.w * r.h > MAX_PIXELS
                    || !host.read(buffer, r, &mut |p| {
                        self.observer
                            .check_paper(|i| p.luma(i as u32 % W, i as u32 / W) >> 4);
                    })
                    || !self.observer.active
                {
                    self.stop();
                    return None;
                }
                if host.on_screen() != Some(buffer) {
                    self.confirmed_at = None;
                    self.observer.invalidate_width();
                    return None;
                }
            }
        }
        let mut appeared = false;
        // The device invalidates cache lines for each read. Inspect only the
        // pending path and its previous anchor, never the whole 4.6 MP page.
        if !host.read(buffer, area, &mut |p| {
            let level = |i: usize| p.luma(i as u32 % W, i as u32 / W) >> 4;
            appeared = waiting.is_some_and(|p| level(p) == 0);
            if let Some(e) = self.observer.inspect_prefix(t, level, false, count) {
                self.confirmed_at = e.candidate.then_some(t);
            }
        }) {
            self.stop();
        } else if host.on_screen() != Some(buffer) {
            self.confirmed_at = None;
            self.observer.invalidate_width();
        } else if appeared && self.observer.active {
            return Some(buffer);
        }
        None
    }

    // Only the explicit plain black pen mode may precede app evidence.
    // Send a bounded prefix of real samples, never extrapolated points.
    pub fn preview(&mut self, host: &mut dyn Host) -> bool {
        if self.mode != TrialMode::PlainBlackPen
            || !self.observer.ready()
            || self.observer.width.is_some()
            || self.observer.lifted()
        {
            return false;
        }
        let path = self.observer.pending();
        let (Some(&first), Some(&tip)) = (path.first(), path.last()) else {
            return false;
        };
        let now = host.now();
        if !(0.0..=0.075).contains(&(now - first.t)) || tip.pressure <= 0 {
            return false;
        }
        if self
            .previewed
            .is_some_and(|p| tip.t - p.t < 0.030 || (tip.x, tip.y) == (p.x, p.y))
        {
            return false;
        }
        let dot = [first, first];
        let path = if path.len() == 1 { &dot[..] } else { path };
        let original = Rect {
            x: first.x as u32,
            y: first.y as u32,
            w: 1,
            h: 1,
        };
        let Some(mut mask) = self.mask(path, original, 160.0, 5) else {
            return false;
        };
        if mask.rest.is_some() {
            return false;
        }
        self.start_at.get_or_insert(tip.t);
        self.previewed = Some(tip);
        let sent = crate::host::send_prepared(
            host,
            Request::fast(mask.area),
            Why::Pen,
            &mut |piece, p| mask.stamp(piece, p),
        );
        self.record(host.now(), mask, sent);
        sent != Sent::Refused
    }

    pub fn plan(&self, t: f64, original: Rect) -> Option<Mask> {
        if self.mode == TrialMode::Off || !self.observer.ready() || self.observer.expired(t) {
            return None;
        }
        // Carry the early stroke through the first real app update.
        // Otherwise an older app picture can erase the preview before the
        // observer has seen enough samples to estimate the brush.
        if self.mode == TrialMode::PlainBlackPen
            && self.start_at.is_some_and(|start| t - start <= 0.120)
            && !self.observer.lifted()
            && self.observer.width.is_none_or(|w| (4..=6).contains(&w))
            && self.observer.path.len() >= 2
        {
            if let Some(mask) = self.mask(&self.observer.path, original, 192.0, 5) {
                return Some(mask);
            }
        }
        let path = self.observer.pending();
        if !self.has_evidence(t) || path.len() < 2 || t - path[0].t > 0.350 {
            return None;
        }
        self.mask(path, original, 600.0, self.observer.width?)
    }

    fn mask(&self, path: &[Sample], original: Rect, max_len: f64, width: usize) -> Option<Mask> {
        let width = width.clamp(1, 7);
        let width_at = |s: Sample| {
            let (learned, count) = self.observer.widths[pressure_bin(s)];
            // Reuse a measured width at this pressure. For a sharp drop
            // into a new range, show a narrower core until the app catches up.
            let delta = path[0].pressure - s.pressure;
            if count >= 3 && (delta.abs() >= 1024 || learned < width) {
                learned.clamp(1, 7) as i32
            } else if delta >= 1024 {
                ((width as i32 * s.pressure) / path[0].pressure.max(1)).clamp(1, width as i32)
            } else {
                width as i32
            }
        };
        let mut area = original;
        let mut footprint = None;
        let mut length = 0.0;
        let mut points = 1;
        for pair in path.windows(2) {
            let (a, b) = (pair[0], pair[1]);
            let d = f64::from(a.x - b.x).hypot(f64::from(a.y - b.y));
            length += d;
            if d > 32.0 {
                return None;
            }
            if length > max_len {
                return None;
            }
            let w = width_at(b);
            let segment = around((a.x, a.y), (b.x, b.y), w / 2)?;
            let next = union(area, segment);
            if next.w * next.h > MAX_PIXELS {
                break;
            }
            area = next;
            footprint = Some(footprint.map_or(segment, |r| union(r, segment)));
            points += 1;
        }
        if points == 1 {
            return None;
        }
        let footprint = footprint?;
        let mut bits = vec![0u64; (footprint.w * footprint.h).div_ceil(64) as usize];
        for pair in path[..points].windows(2) {
            let (a, b) = (pair[0], pair[1]);
            raster_line((a.x, a.y), (b.x, b.y), width_at(b), |x, y| {
                if x >= footprint.x as i32
                    && y >= footprint.y as i32
                    && x < (footprint.x + footprint.w) as i32
                    && y < (footprint.y + footprint.h) as i32
                {
                    let i = (y as u32 - footprint.y) * footprint.w + x as u32 - footprint.x;
                    bits[(i / 64) as usize] |= 1 << (i % 64);
                }
            });
        }
        Some(Mask {
            area,
            footprint,
            bits,
            touched: Default::default(),
            rest: (points < path.len()).then_some(points - 1),
        })
    }

    // A long diagonal can fill the box budget while the last few points
    // are still pending. After lift there may be no further fast send.
    pub fn submitted(&mut self, host: &mut dyn Host, mask: Mask, sent: Sent) {
        let now = host.now();
        let tail = mask.rest.and_then(|start| {
            if sent != Sent::Taken
                || !self.observer.lifted()
                || self.observer.expired(now)
                || !self.has_evidence(now)
            {
                return None;
            }
            let rest = self.observer.pending().get(start..)?;
            let p = rest.first()?;
            self.mask(
                rest,
                around((p.x, p.y), (p.x, p.y), 0)?,
                128.0,
                self.observer.width?,
            )
            .filter(|m| m.rest.is_none())
        });
        self.record(now, mask, sent);
        if let Some(mut tail) = tail {
            let result = crate::host::send_prepared(
                host,
                Request::fast(tail.area),
                Why::Pen,
                &mut |piece, p| tail.stamp(piece, p),
            );
            self.record(host.now(), tail, result);
        }
    }

    fn record(&mut self, t: f64, mask: Mask, sent: Sent) {
        if sent == Sent::Refused {
            return;
        }
        if sent == Sent::Taken {
            if self.observer.lifted() {
                self.stop();
            }
            self.sends += 1;
        }
        // Either buffer might have reached the panel during a swap.
        for (owed, touched) in self.dirty.iter_mut().zip(mask.touched) {
            if let Some(at) = touched.get() {
                owed.add(at);
            }
        }
        self.repair_at = t + 0.350;
    }

    pub fn repair(&mut self, host: &mut dyn Host) {
        if host.now() < self.repair_at {
            return;
        }
        let Some(first) = self.dirty.iter().position(|r| r.get().is_some()) else {
            return;
        };
        let mut at = self.dirty[first].get().unwrap();
        let mut last = first;
        for (i, r) in self.dirty.iter().enumerate().skip(first + 1) {
            let Some(next) = r.get() else { break };
            let joined = union(at, next);
            if joined.w * joined.h * 4 > 5 * (at.w * at.h + next.w * next.h) {
                break;
            }
            at = joined;
            last = i;
        }
        let buffer = host.on_screen();
        if buffer.is_some()
            && host.send(Request::quality(at), Why::Greys)
            && host.on_screen() == buffer
        {
            self.dirty[first..=last].fill(Region::default());
        } else {
            self.repair_at = host.now() + 0.100;
        }
    }
}

pub(crate) struct Mask {
    pub area: Rect,
    footprint: Rect,
    touched: Repairs,
    rest: Option<usize>,
    bits: Vec<u64>,
}
impl Mask {
    pub fn stamp(&mut self, piece: Rect, p: &mut Picture) {
        let r = self.footprint;
        let Some(part) = crate::area::common(piece, r) else {
            return;
        };
        // send_prepared splits the expanded request into full-width rows.
        let start = (part.y - r.y) * r.w;
        let end = start + part.h * r.w;
        for word in start / 64..end.div_ceil(64) {
            let mut bits = self.bits[word as usize];
            while bits != 0 {
                let i = word * 64 + bits.trailing_zeros();
                bits &= bits - 1;
                if i < start || i >= end {
                    continue;
                }
                let (x, y) = (r.x + i % r.w, r.y + i / r.w);
                if x >= part.x && x < part.x + part.w && p.luma(x, y) >= 240 {
                    p.set(x, y, 0);
                    self.touched[(y / BAND) as usize].add(Rect { x, y, w: 1, h: 1 });
                }
            }
        }
    }
}

// SPDX-License-Identifier: AGPL-3.0-only
//! The closed panel driver and the panel, as far as they were measured. `RULES` says what each rule rests on;
//! tests/driver_model.rs holds them against the tablet's own numbers.
use serde::Serialize;

/// Panel pixels: X runs down the page, Y from its right edge to its left.
pub const W: usize = 2480;
pub const H: usize = 1860;
/// One panel frame, seconds.
pub const FRAME_S: f64 = 1.0 / 85.0;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Why { Pen, White, Greys, Settle, Live, Clean, Asked, Sleep, Test }

/// How sure a rule is.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Basis { Measured, Reported, Assumed, Open }

#[derive(Serialize)]
pub struct Rule { pub id: &'static str, pub basis: Basis, pub rule: &'static str, pub evidence: &'static str }

pub const RULES: &[Rule] = &[
    Rule { id: "sixteen-levels", basis: Basis::Measured, rule: "The driver compares in 16 levels: a step inside one level is no change.", evidence: "clean-up after 0>8, 255>248, 255>240: 0 frames; after 0>16, 255>236: 29 (2026-12-26)" },
    Rule { id: "compares-with-last-sent", basis: Basis::Measured, rule: "A partial update drives only pixels that differ from the last picture the driver was sent there.", evidence: "grey sent fast, then the quality pass: 0 frames for shades 30, 64, 128, 236" },
    Rule { id: "frames", basis: Basis::Measured, rule: "Fast 13 frames, quality 29, at 85 a second; by temperature as in go103_frames.", evidence: "counted for every send of the chart test" },
    Rule { id: "copy-in-call", basis: Basis::Measured, rule: "The picture is copied during the update call.", evidence: "picture put back right after the call: 12 of 12 right" },
    Rule { id: "call-time", basis: Basis::Measured, rule: "The call takes 12 ms, 2.5 ms when it follows the one before at once.", evidence: "8.9 to 15.1 ms apart, 2.3 to 2.8 ms after four sends in a row" },
    Rule { id: "fast-end", basis: Basis::Measured, rule: "Fast updates of one place overlap; each ends 180 ms after its own call.", evidence: "171 to 204 ms at gaps of 12 to 90 ms" },
    Rule { id: "quality-end", basis: Basis::Measured, rule: "A quality update starts about 100 ms after the call.", evidence: "first frame after 90 to 120 ms (2026-12-24)" },
    Rule { id: "fast-greys", basis: Basis::Reported, rule: "A fast update leaves a grey pixel as it was on the glass, though the driver counts it as drawn.", evidence: "strokes missing in Excalidraw, seen by the owner; the counter cannot tell" },
    Rule { id: "full-flash", basis: Basis::Reported, rule: "A full-mode update of any size flashes the whole panel.", evidence: "seen once by the owner (2026-12-26)" },
    Rule { id: "copy-moment", basis: Basis::Assumed, rule: "The copy is taken at the end of the call: a picture the app shows during the call is the one copied.", evidence: "the least favourable moment; Scene::copy_at changes it" },
    Rule { id: "many-boxes", basis: Basis::Open, rule: "Not modelled: eight fast boxes 110 to 130 ms apart lost some.", evidence: "8 of 8 drawn at 150 ms, 6 at 130, 4 at 110 (2026-12-24); fits badly with fast-end" },
    Rule { id: "same-twice", basis: Basis::Open, rule: "Not modelled: a black copy sent twice over one place, or put back 15 ms late, left the quality pass nothing to do.", evidence: "0 frames where the model says 29, 8 of 8 and 12 of 12" },
    Rule { id: "ghosting", basis: Basis::Open, rule: "Not modelled: ghosting and how dark ink is.", evidence: "only eyes can tell" },
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Rect { pub x: usize, pub y: usize, pub w: usize, pub h: usize }
impl Rect {
    pub fn has(&self, x: usize, y: usize) -> bool { x >= self.x && y >= self.y && x < self.x + self.w && y < self.y + self.h }
    /// The box round both.
    pub fn with(self, o: Rect) -> Rect { let (x, y) = (self.x.min(o.x), self.y.min(o.y)); Rect { x, y, w: (self.x + self.w).max(o.x + o.w) - x, h: (self.y + self.h).max(o.y + o.h) - y } }
}

/// One update, as the driver took it. `at` is a panel box.
#[derive(Clone, Debug, Serialize)]
pub struct Update {
    pub n: u32, pub why: Why, pub wave: u8, pub full: bool, pub at: Rect,
    /// Seconds: the call, the moment the picture was copied, the call's return, the last frame on the glass.
    pub call: f64, pub copied: f64, pub back: f64, pub done: f64,
    /// Pixels the driver found changed, and the frames it drove for them.
    pub changed: usize, pub frames: u32,
    /// The app showed a new picture between the engine's preparation and the copy.
    pub swapped: bool,
}

pub struct Panel {
    /// What the driver believes is shown and what the glass shows, 0 black to 15 white.
    pub believed: Vec<u8>, pub glass: Vec<u8>,
    /// The newest update that has landed on each pixel: an older one ending later does not undo it.
    landed: Vec<u32>, under_way: Vec<(f64, u32, Vec<(u32, u8)>)>,
    pub updates: Vec<Update>, pub celsius: i32, last_call_end: f64,
}

pub fn level(luma: u8) -> u8 { luma >> 4 }

extern "C" { fn sim_frames(wave: i32, celsius: i32) -> i32; }

impl Panel {
    pub fn new(page: &[u8]) -> Panel {
        let l: Vec<u8> = page.iter().map(|p| level(*p)).collect();
        Panel { believed: l.clone(), glass: l, landed: vec![0; W * H], under_way: vec![], updates: vec![], celsius: 30, last_call_end: f64::MIN }
    }
    /// How long an update called now holds its caller, seconds.
    pub fn call_time(&self, now: f64) -> f64 { if now - self.last_call_end < 0.002 { 0.0025 } else { 0.012 } }
    pub fn call_ended(&mut self, now: f64) { self.last_call_end = now; if let Some(u) = self.updates.last_mut() { u.back = now } }

    /// The driver copies `luma(x, y)` in the box and drives what changed.
    #[allow(clippy::too_many_arguments)]
    pub fn update(&mut self, call: f64, copied: f64, at: Rect, wave: u8, full: bool, why: Why, swapped: bool, luma: impl Fn(usize, usize) -> u8) -> &Update {
        let n = self.updates.len() as u32 + 1;
        let (mut changed, mut draw) = (0, vec![]);
        for y in at.y..at.y + at.h {
            for x in at.x..at.x + at.w {
                let (i, l) = (y * W + x, level(luma(x, y)));
                if !full && self.believed[i] == l { continue; }
                changed += 1;
                self.believed[i] = l;
                if wave == 2 || l == 0 || l == 15 { draw.push((i as u32, l)); }
            }
        }
        let frames = if changed > 0 { unsafe { sim_frames(wave as i32, self.celsius) as u32 } } else { 0 };
        let done = match (frames, wave) { (0, _) => copied, (f, 2) => call + 0.10 + f as f64 * FRAME_S, (f, _) => call + 0.027 + f as f64 * FRAME_S };
        self.under_way.push((done, n, draw));
        self.updates.push(Update { n, why, wave, full, at, call, copied, back: copied, done, changed, frames, swapped });
        self.updates.last().unwrap()
    }
    /// When the last update under way will have landed.
    pub fn at_rest(&self) -> f64 { self.under_way.iter().map(|u| u.0).fold(0.0, f64::max) }
    /// The glass at `now`.
    pub fn settle_to(&mut self, now: f64) {
        for (_, n, px) in self.under_way.extract_if(.., |u| u.0 <= now) {
            for (i, l) in px { if self.landed[i as usize] < n { self.landed[i as usize] = n; self.glass[i as usize] = l; } }
        }
    }
}

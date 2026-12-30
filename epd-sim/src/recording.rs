// SPDX-License-Identifier: AGPL-3.0-only
//! Strokes recorded on the tablet with tools/pendemo, played back through the engine.
//!
//! One event a line, times in ms, positions on the panel: `N t x y` the pen lands, `S t x y` moves, `U t` lifts,
//! `notes` alone on a line: made in our Notes, where the engine draws the ink; `browser`: in Excalidraw; `drawing ms`: how long a picture took to be drawn. `A t s` the app drew all samples up to time s, `P t` a new picture was seen on the plane.
use crate::world::{Flip, Op, Pen, Sample};
use crate::scene::{Run, Scene};

#[derive(Clone, Default)]
pub struct Recording { pub pen: Vec<Sample>, draws: Vec<(f64, f64)>, pictures: Vec<f64>, notes: bool, browser: bool, drawing_ms: Option<f64> }

impl Recording {
    pub fn parse(text: &str) -> Result<Recording, String> {
        let mut r = Recording::default();
        for (n, l) in text.lines().enumerate().filter(|(_, l)| !l.is_empty() && !l.starts_with('#')) {
            let w: Vec<&str> = l.split_whitespace().collect();
            if w == ["notes"] { r.notes = true; continue; }
            if w == ["browser"] { r.browser = true; continue; }
            if let ["drawing", ms] = w[..] { r.drawing_ms = Some(ms.parse().map_err(|_| format!("line {}: how many ms?", n + 1))?); continue; }
            let num = |k: usize| w.get(k).and_then(|v| v.parse::<f64>().ok()).ok_or(format!("line {}: {l:?} needs a number in place {k}", n + 1));
            let t = 1.1 + num(1)? / 1000.0;
            match w[0] {
                "N" | "S" => r.pen.push(Sample { t, kind: if w[0] == "N" { Pen::Down } else { Pen::Move }, x: num(2)? as i32, y: num(3)? as i32, pressure: 2000 }),
                "U" => { let p = *r.pen.last().ok_or(format!("line {}: a lift before any stroke", n + 1))?; r.pen.push(Sample { t, kind: Pen::Up, ..p }); r.pen.push(Sample { t: t + 0.001, kind: Pen::Away, ..p }); }
                "A" => r.draws.push((t, 1.1 + num(2)? / 1000.0)),
                "P" => r.pictures.push(t),
                k => return Err(format!("line {}: {k:?} is none of N S U A P", n + 1)),
            }
        }
        Ok(r)
    }
    /// The picture that first held a sample: the first one seen after the app drew it.
    fn held(&self, sample: f64) -> Option<f64> {
        let drawn = self.draws.iter().filter(|d| d.1 >= sample - 0.001).map(|d| d.0).min_by(f64::total_cmp)?;
        self.pictures.iter().copied().find(|p| *p >= drawn)
    }
    pub fn scene(&self) -> Scene {
        let mut app = if self.notes { crate::App::notes() } else if self.browser { crate::App::excalidraw() } else { crate::App::plain() };
        if let Some(ms) = self.drawing_ms { app.drawing_ms = ms; }
        let mut flips: Vec<Flip> = self.pictures.iter().map(|t| Flip { t: *t, ops: vec![] }).collect();
        for w in self.pen.windows(2).filter(|w| w[1].kind == Pen::Move) {
            if let Some(f) = self.held(w[1].t).and_then(|t| flips.iter_mut().find(|f| f.t == t)) { f.ops.push(Op::Line { a: (w[0].x, w[0].y), b: (w[1].x, w[1].y), width: app.width, shade: app.shade }); }
        }
        Scene::recorded(app, self.pen.clone(), flips)
    }
    /// Of each pen sample's ink, seconds from the picture that first held it to its update.
    pub fn waits(&self, run: &Run) -> Vec<Option<f64>> {
        let samples = self.pen.iter().filter(|s| matches!(s.kind, Pen::Down | Pen::Move));
        self.delays(run).into_iter().zip(samples).map(|(d, s)| Some(d? - (self.held(s.t)? - s.t))).collect()
    }
    pub fn delays(&self, run: &Run) -> Vec<Option<f64>> { run.delays(Some(&|t| self.held(t))) }
}

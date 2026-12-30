// SPDX-License-Identifier: AGPL-3.0-only
//! The simulated panel behind `epd_boox::Display`, the interface the tablet has too: an experiment written once runs on both.
use crate::panel::{Panel, Rect as Area, Why, FRAME_S, H, W};
use epd_boox::{Display, Error, Result, Status};
use epd_engine::{Mode, Picture, Rect, Request};

pub struct SimDisplay { pub panel: Panel, bytes: Vec<u8>, now: f64 }

impl SimDisplay {
    /// A panel at rest showing one shade.
    pub fn new(shade: u8) -> SimDisplay { SimDisplay { panel: Panel::new(&vec![shade; W * H]), bytes: vec![shade; W * H * 4], now: 0.0 } }
}

impl Display for SimDisplay {
    fn update(&mut self, r: Request) -> Result<Rect> {
        let at = r.at.clip().ok_or(Error::OutsidePanel(r.at))?;
        let (call, copied) = (self.now, self.now + self.panel.call_time(self.now));
        let picture = Picture::new(&mut self.bytes, W * 4);
        let b = Area { x: at.x as usize, y: at.y as usize, w: at.w as usize, h: at.h as usize };
        self.panel.update(call, copied, b, r.wave as u8, r.mode == Mode::Full, Why::Test, false, |x, y| picture.luma(x as u32, y as u32));
        self.panel.call_ended(copied);
        self.wait(copied - call);
        Ok(at)
    }
    fn status(&mut self) -> Result<Status> {
        // Updates driven at the same time share their frames.
        let mut runs: Vec<(f64, f64)> = self.panel.updates.iter().filter(|u| u.frames > 0).map(|u| (u.done - u.frames as f64 * FRAME_S, u.done)).collect();
        runs.sort_by(|a, b| a.0.total_cmp(&b.0));
        let (mut frames, mut upto) = (0.0, f64::MIN);
        for (from, to) in &runs { let (a, b) = (from.max(upto), to.min(self.now)); if b > a { frames += (b - a) / FRAME_S; } upto = to.max(upto); }
        Ok(Status { frames: (frames + 1e-6) as u64, idle: !runs.iter().any(|r| r.0 <= self.now && self.now < r.1) })
    }
    fn picture(&mut self, f: &mut dyn FnMut(&mut Picture)) -> Result<()> { f(&mut Picture::new(&mut self.bytes, W * 4)); Ok(()) }
    fn now(&self) -> f64 { self.now }
    fn wait(&mut self, seconds: f64) { self.now += seconds; self.panel.settle_to(self.now); }
}

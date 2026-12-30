// SPDX-License-Identifier: AGPL-3.0-only
//! One update, and what the panel did for it by its own frame counter.
use crate::{Display, Result};
use epd_engine::{Rect, Request};
use serde::Serialize;

#[derive(Clone, Copy, Debug, Serialize)]
pub struct Measured {
    pub request: Request,
    /// How long the call held us.
    pub call_ms: f64,
    /// From the call to the first and the last frame; none if the panel was not driven.
    pub first_frame_ms: Option<f64>,
    pub last_frame_ms: Option<f64>,
    pub frames: u64,
}

const LOOK_S: f64 = 0.002;
/// No new frame for this long is the end; the first one comes 90 to 120 ms after the call.
const QUIET_S: f64 = 0.3;
const LONGEST_S: f64 = 5.0;

/// Waits until the panel stands still.
pub fn wait_idle(d: &mut dyn Display) -> Result<u64> {
    let start = d.now();
    let (mut seen, mut since) = (d.status()?.frames, start);
    while d.now() - since < QUIET_S && d.now() - start < LONGEST_S {
        d.wait(LOOK_S);
        let s = d.status()?;
        if s.frames != seen { (seen, since) = (s.frames, d.now()); }
    }
    Ok(seen)
}

pub fn measure(d: &mut dyn Display, request: Request) -> Result<Measured> {
    let before = wait_idle(d)?;
    let call = d.now();
    d.update(request)?;
    let back = d.now();
    let (mut seen, mut first, mut last) = (before, None, None);
    while d.now() - last.unwrap_or(back) < QUIET_S && d.now() - call < LONGEST_S {
        let s = d.status()?;
        if s.frames != seen { let t = d.now(); seen = s.frames; first = first.or(Some(t)); last = Some(t); }
        d.wait(LOOK_S);
    }
    let ms = |t: f64| (t - call) * 1000.0;
    Ok(Measured { request, call_ms: ms(back), first_frame_ms: first.map(ms), last_frame_ms: last.map(ms), frames: seen - before })
}

/// Paints a box in one shade, sends it as asked, then puts the picture back and cleans up with a quality update.
/// The picture is put back even if sending failed.
pub fn square(d: &mut dyn Display, request: Request, shade: u8) -> Result<[Measured; 2]> {
    let at: Rect = request.at.clip().ok_or(crate::Error::OutsidePanel(request.at))?;
    let mut kept = vec![];
    d.picture(&mut |p| {
        kept = p.copy(at);
        for y in at.y..at.y + at.h { for x in at.x..at.x + at.w { p.set(x, y, shade); } }
    })?;
    let shown = measure(d, request);
    d.picture(&mut |p| p.put(at, &kept))?;
    let back = measure(d, Request::quality(at));
    Ok([shown?, back?])
}

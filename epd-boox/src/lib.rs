// SPDX-License-Identifier: AGPL-3.0-only
//! The Go 10.3's panel, from Rust. `Display` is the whole interface; the tablet (`tablet::Tablet`) and the simulator
//! (`epd_sim::display::SimDisplay`) both have it, so what is written against it runs on either.
//! BOOX's kernel driver is closed and stays as it is: this replaces our C code that calls it. The picture on the screen comes
//! from ../epd-linux; boxes, waveforms and requests are the engine's (`epd_engine::panel`).
use epd_engine::{Picture, Rect, Request};
use serde::Serialize;
use std::fmt;

pub mod measure;
pub mod wire;
#[cfg(any(target_os = "linux", target_os = "android"))]
mod ebc;
#[cfg(any(target_os = "linux", target_os = "android"))]
pub mod tablet;

/// What the driver's status file says.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Status {
    /// Frames the panel has been driven since the start. The only evidence that an update did anything.
    pub frames: u64,
    /// Nothing is being driven.
    pub idle: bool,
}

impl Status {
    /// `... epdc_active_luts[0x0][0x0][0x0][0x0] all_frames_completed[0] frame[127828:127828:127828]`
    pub fn parse(text: &str) -> Option<Status> {
        let after = |key: &str| text.find(key).map(|i| &text[i + key.len()..]);
        let frames = after(" frame[")?.split([':', ']']).next()?.trim().parse().ok()?;
        let slots = after("epdc_active_luts[")?.split(' ').next()?;
        let idle = slots.split(['[', ']']).filter(|s| !s.is_empty())
            .map(|s| u64::from_str_radix(s.trim_start_matches("0x"), 16).ok()).collect::<Option<Vec<_>>>()?.iter().all(|s| *s == 0);
        Some(Status { frames, idle })
    }
}

#[derive(Debug)]
pub enum Error {
    /// Not a Go 10.3, or its picture was not found: nothing was touched.
    WrongDevice(String),
    /// Another program drives the panel (the display engine, normally).
    InUse,
    /// The owner's stop file is there: /data/local/tmp/panel.stop
    Stopped,
    /// The box is empty or outside the panel.
    OutsidePanel(Rect),
    /// A system call failed.
    Io(&'static str, std::io::Error),
    /// The status file does not read as expected.
    Status(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Error::WrongDevice(why) => write!(f, "not a Go 10.3 as expected: {why}"),
            Error::InUse => write!(f, "another program drives the panel (the display engine?)"),
            Error::Stopped => write!(f, "the stop file is there: nothing is sent"),
            Error::OutsidePanel(r) => write!(f, "empty or outside the panel: {r:?}"),
            Error::Io(what, e) => write!(f, "{what}: {e}"),
            Error::Status(s) => write!(f, "status file not understood: {s:?}"),
        }
    }
}
impl std::error::Error for Error {}
#[cfg(any(target_os = "linux", target_os = "android"))]
impl From<epd_linux::Error> for Error { fn from(e: epd_linux::Error) -> Error { Error::Io(e.what, e.why) } }
pub type Result<T> = std::result::Result<T, Error>;

/// A panel that can be driven.
pub trait Display {
    /// Sends one update; it returns when the driver has copied the picture, before the panel is done. Returns the box sent.
    fn update(&mut self, request: Request) -> Result<Rect>;
    fn status(&mut self) -> Result<Status>;
    /// Reads or changes the picture on the screen.
    fn picture(&mut self, f: &mut dyn FnMut(&mut Picture)) -> Result<()>;
    /// Seconds, from any start.
    fn now(&self) -> f64;
    fn wait(&mut self, seconds: f64);
}

#[cfg(test)]
mod tests {
    use super::*;
    const REAL: &str = "epdctask_status[0] wf_status[99] wftask_wf_status[99] wftask_status[0] wb_status[30] wb_wf_status[0] cb_state[99] epdc_active_luts[0x0][0x0][0x0][0x0] all_frames_completed[0] frame[127828:127828:127828]\n";

    #[test]
    fn reads_the_tablets_status_line() {
        assert_eq!(Status::parse(REAL), Some(Status { frames: 127828, idle: true }));
        assert!(!Status::parse(&REAL.replace("[0x0] all", "[0x20] all")).unwrap().idle);
        for bad in ["", "frame[1", " frame[x:1:1]", &REAL.replace("luts[0x0]", "luts[zz]")] { assert_eq!(Status::parse(bad), None, "{bad}"); }
    }
}

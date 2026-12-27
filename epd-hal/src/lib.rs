// SPDX-License-Identifier: AGPL-3.0-only
//! The Go 10.3's panel, from Rust. `Display` is the whole interface; the tablet (`tablet::Tablet`) and the simulator
//! (`epd_sim::SimDisplay`) both have it, so what is written against it runs on either.
//! BOOX's kernel driver is closed and stays as it is: this replaces our C code that calls it.
use serde::Serialize;
use std::fmt;

pub mod measure;
pub mod wire;
#[cfg(all(target_os = "android", feature = "engine"))]
pub mod engine;
#[cfg(any(target_os = "linux", target_os = "android"))]
mod screen;
#[cfg(any(target_os = "linux", target_os = "android"))]
mod sys;
#[cfg(any(target_os = "linux", target_os = "android"))]
pub mod input;
#[cfg(any(target_os = "linux", target_os = "android"))]
pub mod tablet;

/// Panel pixels: X runs down the page as it is held, Y from its right edge to its left.
pub const W: u32 = 2480;
pub const H: u32 = 1860;

/// A box in panel pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Rect { pub x: u32, pub y: u32, pub w: u32, pub h: u32 }

impl Rect {
    pub const ALL: Rect = Rect { x: 0, y: 0, w: W, h: H };
    /// The part on the panel, if there is any.
    pub fn clip(self) -> Option<Rect> {
        if self.x >= W || self.y >= H || self.w == 0 || self.h == 0 { return None; }
        Some(Rect { w: self.w.min(W - self.x), h: self.h.min(H - self.y), ..self })
    }
}

/// How the panel is driven. Only the three that were seen working on this glass.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Wave {
    /// DU: black and white, about 180 ms. Greys are not drawn.
    Fast = 1,
    /// GC16: 16 greys, about 450 ms.
    Quality = 2,
    /// A2: black and white, the shortest, leaves the most behind.
    Fastest = 4,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    /// Only pixels that differ from what the driver was sent there before.
    Changed = 0,
    /// Every pixel. Flashes the whole panel, whatever the box.
    Full = 1,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Request { pub at: Rect, pub wave: Wave, pub mode: Mode }

impl Request {
    pub fn fast(at: Rect) -> Request { Request { at, wave: Wave::Fast, mode: Mode::Changed } }
    pub fn quality(at: Rect) -> Request { Request { at, wave: Wave::Quality, mode: Mode::Changed } }
}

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
pub type Result<T> = std::result::Result<T, Error>;

/// The picture on the screen, 32 bits a pixel. The driver takes its pixels from here during `Display::update`.
pub struct Picture<'a> { pub(crate) bytes: &'a mut [u8], pub(crate) pitch: usize }

impl<'a> Picture<'a> {
    pub fn new(bytes: &'a mut [u8], pitch: usize) -> Picture<'a> {
        assert!(pitch >= W as usize * 4 && bytes.len() >= pitch * H as usize, "the picture is smaller than the panel");
        Picture { bytes, pitch }
    }
    fn index(&self, x: u32, y: u32) -> usize { assert!(x < W && y < H, "{x},{y} is outside the panel"); y as usize * self.pitch + x as usize * 4 }
    /// Brightness, 0 black to 255 white, weighed as the C engine does.
    pub fn luma(&self, x: u32, y: u32) -> u8 { let i = self.index(x, y); ((self.bytes[i] as u32 + 2 * self.bytes[i + 1] as u32 + self.bytes[i + 2] as u32) / 4) as u8 }
    /// A piece of one row, 4 bytes a pixel.
    pub fn row(&self, x: u32, y: u32, w: u32) -> &[u8] { assert!(x + w <= W && y < H); let i = y as usize * self.pitch + x as usize * 4; &self.bytes[i..i + w as usize * 4] }
    pub fn row_mut(&mut self, x: u32, y: u32, w: u32) -> &mut [u8] { assert!(x + w <= W && y < H); let i = y as usize * self.pitch + x as usize * 4; &mut self.bytes[i..i + w as usize * 4] }
    /// A grey, the fourth byte left alone.
    pub fn set(&mut self, x: u32, y: u32, shade: u8) { let i = self.index(x, y); self.bytes[i..i + 3].fill(shade); }
    /// A box's pixels, to put back later.
    pub fn copy(&self, at: Rect) -> Vec<u8> {
        (at.y..at.y + at.h).flat_map(|y| { let i = self.index(at.x, y); &self.bytes[i..i + at.w as usize * 4] }).copied().collect()
    }
    pub fn put(&mut self, at: Rect, pixels: &[u8]) {
        for (y, row) in (at.y..at.y + at.h).zip(pixels.chunks_exact(at.w as usize * 4)) { let i = self.index(at.x, y); self.bytes[i..i + row.len()].copy_from_slice(row); }
    }
}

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
        assert_eq!(Status::parse(&REAL.replace("[0x0] all", "[0x20] all")).unwrap().idle, false);
        for bad in ["", "frame[1", " frame[x:1:1]", &REAL.replace("luts[0x0]", "luts[zz]")] { assert_eq!(Status::parse(bad), None, "{bad}"); }
    }
    #[test]
    fn boxes_are_cut_to_the_panel() {
        let r = |x, y, w, h| Rect { x, y, w, h };
        assert_eq!(r(2400, 1800, 500, 500).clip(), Some(r(2400, 1800, 80, 60)));
        assert_eq!(r(8, 8, u32::MAX, u32::MAX).clip(), Some(r(8, 8, 2472, 1852)));
        for none in [r(2480, 0, 8, 8), r(0, 1860, 8, 8), r(0, 0, 0, 8), r(0, 0, 8, 0)] { assert_eq!(none.clip(), None); }
    }
    #[test]
    fn a_box_put_back_is_as_before() {
        let pitch = 2496 * 4;
        let mut bytes: Vec<u8> = (0..pitch * H as usize).map(|i| (i * 7 % 251) as u8).collect();
        let before = bytes.clone();
        let at = Rect { x: 2470, y: 1850, w: 10, h: 10 };
        let mut p = Picture::new(&mut bytes, pitch);
        let kept = p.copy(at);
        p.set(2479, 1859, 0);
        assert_eq!(p.luma(2479, 1859), 0);
        p.put(at, &kept);
        assert!(bytes == before);
    }
}

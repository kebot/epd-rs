// SPDX-License-Identifier: AGPL-3.0-only
//! The pen and the touch screen as the kernel gives them. Android keeps getting every event: nothing is grabbed.
use crate::{sys, which::{bit, kind, Kind}};
use std::{fs::{self, File, OpenOptions}, io::{self, Read}, os::unix::fs::OpenOptionsExt};

pub use crate::which::{MT_X, MT_Y, PRESSURE, TOOL_BRUSH, TOOL_PEN, TOOL_RUBBER, TOUCH, X, Y};

/// One event: when (seconds, `crate::monotonic`), kind, code, value.
pub type Raw = (f64, u16, u16, i32);

pub struct Device { file: File, pub name: String, buf: Vec<u8> }

impl Device {
    fn open(path: &std::path::Path) -> io::Result<Device> {
        let file = OpenOptions::new().read(true).custom_flags(libc::O_NONBLOCK).open(path)?;
        let mut name = [0; 64];
        let n = sys::input_call(&file, 0x06, &mut name).unwrap_or(0);
        Ok(Device { file, name: String::from_utf8_lossy(&name[..n]).trim_end_matches('\0').into(), buf: vec![0; 24 * 64] })
    }
    /// Value now and largest value of an axis.
    pub fn axis(&self, code: u16) -> Option<(i32, i32)> {
        let mut b = [0; 24];
        sys::input_call(&self.file, 0x40 + code as u32, &mut b).ok()?;
        let at = |i: usize| i32::from_ne_bytes(b[i * 4..i * 4 + 4].try_into().unwrap());
        (at(2) > 0).then(|| (at(0), at(2)))
    }
    /// Which keys are down now; None if the kernel would not say.
    pub fn keys<const N: usize>(&self, codes: [u16; N]) -> Option<[bool; N]> { let mut b = [0; 96]; sys::input_call(&self.file, 0x18, &mut b).ok()?; Some(codes.map(|c| bit(&b, c))) }
    fn has(&self, kind: u32) -> [u8; 96] { let mut b = [0; 96]; let _ = sys::input_call(&self.file, 0x20 + kind, &mut b); b }
    /// What has come since the last time.
    pub fn read(&mut self, out: &mut impl Extend<Raw>) -> io::Result<()> {
        loop {
            match self.file.read(&mut self.buf) {
                Ok(0) => return Ok(()),
                Ok(n) => {
                    out.extend(self.buf[..n].as_chunks::<24>().0.iter().map(|e| {
                        let long = |i: usize| i64::from_ne_bytes(e[i..i + 8].try_into().unwrap()) as f64;
                        (long(0) + long(8) / 1e6, u16::from_ne_bytes([e[16], e[17]]), u16::from_ne_bytes([e[18], e[19]]), i32::from_ne_bytes(e[20..24].try_into().unwrap()))
                    }));
                    if n < self.buf.len() { return Ok(()); }
                }
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => return Ok(()),
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) => return Err(e),
            }
        }
    }
    pub fn file(&self) -> &File { &self.file }
}

/// The pen and the touch screen.
pub fn find() -> (Option<Device>, Option<Device>) {
    let (mut pen, mut touch) = (None, None);
    let Ok(dir) = fs::read_dir("/dev/input") else { return (None, None) };
    for path in dir.flatten().map(|e| e.path()).filter(|p| p.file_name().is_some_and(|n| n.to_string_lossy().starts_with("event"))) {
        let Ok(d) = Device::open(&path) else { continue };
        let place = match kind(&d.has(1), &d.has(3)) { Some(Kind::Pen) => &mut pen, Some(Kind::Touch) => &mut touch, None => continue };
        if place.is_none() { let _ = sys::input_clock_monotonic(&d.file); *place = Some(d); }
    }
    (pen, touch)
}

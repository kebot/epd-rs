// SPDX-License-Identifier: AGPL-3.0-only
//! The pen and the touch screen as the kernel gives them. Android keeps getting every event: nothing is grabbed.
pub use crate::sys::{monotonic, property, wait};
use crate::sys;
use std::{fs::{self, File, OpenOptions}, io::{self, Read}, os::unix::fs::OpenOptionsExt};

pub const X: u16 = 0; pub const Y: u16 = 1; pub const PRESSURE: u16 = 0x18; pub const MT_X: u16 = 0x35; pub const MT_Y: u16 = 0x36;
pub const TOUCH: u16 = 0x14a; pub const TOOL_PEN: u16 = 0x140; pub const TOOL_BRUSH: u16 = 0x142;

/// One event: when (seconds, `monotonic`), kind, code, value.
pub type Raw = (f64, u16, u16, i32);

pub struct Device { file: File, pub name: String, buf: Vec<u8> }

fn bit(bits: &[u8], n: u16) -> bool { bits.get(n as usize / 8).is_some_and(|b| b >> (n % 8) & 1 == 1) }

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
    fn is_pen(&self) -> bool {
        let (k, a) = (self.has(1), self.has(3));
        bit(&a, X) && bit(&a, Y) && bit(&a, PRESSURE) && !bit(&a, MT_X) && bit(&k, TOUCH) && (bit(&k, TOOL_PEN) || bit(&k, TOOL_BRUSH))
    }
    fn is_touch(&self) -> bool { let a = self.has(3); bit(&a, MT_X) && bit(&a, MT_Y) }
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
        let place = if d.is_pen() { &mut pen } else if d.is_touch() { &mut touch } else { continue };
        if place.is_none() { let _ = sys::input_clock_monotonic(&d.file); *place = Some(d); }
    }
    (pen, touch)
}

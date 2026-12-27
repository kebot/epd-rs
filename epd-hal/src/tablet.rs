// SPDX-License-Identifier: AGPL-3.0-only
//! The real panel. Needs root.
use crate::{sys, Display, Error, Picture, Rect, Request, Result, Status, H, W};
use std::{fs::{self, File, OpenOptions}, os::unix::fs::OpenOptionsExt, path::Path, process::Command, time::{Duration, Instant}};

const STATUS: &str = "/sys/class/sepdc/debug/status";
const STOP: &str = "/data/local/tmp/panel.stop";
const LOCK: &str = "/data/local/tmp/panel.lock";

struct Buffer { fb: u32, name: u32, pitch: usize, map: sys::Map }

/// Looks at the panel; drives it only when opened with `drive`.
pub struct Tablet { card: File, planes: Vec<u32>, buffers: Vec<Buffer>, ebc: Option<(File, File)>, marker: u32, start: Instant }

fn io(what: &'static str) -> impl FnOnce(std::io::Error) -> Error { move |e| Error::Io(what, e) }
fn open(path: &'static str) -> Result<File> { OpenOptions::new().read(true).write(true).open(path).map_err(io(path)) }

pub fn status() -> Result<Status> {
    let text = fs::read_to_string(STATUS).map_err(io(STATUS))?;
    Status::parse(&text).ok_or(Error::Status(text))
}

impl Tablet {
    /// For looking only: /dev/ebc is not opened, updates are refused.
    pub fn look() -> Result<Tablet> {
        let mut t = Tablet::open()?;
        t.on_screen()?;
        Ok(t)
    }
    fn open() -> Result<Tablet> {
        let model = Command::new("/system/bin/getprop").arg("ro.product.vendor.model").output().map_err(io("getprop"))?.stdout;
        let model = String::from_utf8_lossy(&model).trim().to_string();
        if model != "Go103" { return Err(Error::WrongDevice(format!("model {model:?}"))); }
        let card = open("/dev/dri/card0")?;
        sys::call(&card, &mut sys::ClientCap { capability: 2, value: 1 }).map_err(io("universal planes"))?;
        let planes = sys::planes(&card).map_err(io("planes"))?;
        Ok(Tablet { card, planes, buffers: vec![], ebc: None, marker: 0, start: Instant::now() })
    }
    /// For driving. Refused while another program does.
    pub fn drive() -> Result<Tablet> {
        let mut t = Tablet::open()?;
        let lock = OpenOptions::new().read(true).write(true).create(true).truncate(false).mode(0o600).open(LOCK).map_err(io(LOCK))?;
        if !sys::lock(&lock).map_err(io(LOCK))? { return Err(Error::InUse); }
        t.on_screen()?;   // only now: see the note on exports there
        t.ebc = Some((open("/dev/ebc")?, lock));
        // not the numbers of the run before: the driver's log names updates by them
        let s = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
        t.marker = (std::process::id().wrapping_mul(7919).wrapping_add((s % 100_000) as u32)) & 0x03ff_ffff;
        Ok(t)
    }
    /// The buffer the screen shows now, as an index into `buffers`. Android takes turns between three.
    fn on_screen(&mut self) -> Result<usize> {
        for &plane in &self.planes {
            let mut p = sys::Plane { plane, ..Default::default() };
            if sys::call(&self.card, &mut p).is_err() || p.fb == 0 { continue; }
            let mut g = sys::Fb { id: p.fb, ..Default::default() };
            if sys::call(&self.card, &mut g).is_err() { continue; }
            if g.handle == 0 { return Err(Error::Io("the screen's buffer", std::io::ErrorKind::PermissionDenied.into())); }
            let close = |handle| { let _ = sys::call(&self.card, &mut sys::GemClose { handle, pad: 0 }); };
            if g.height != H || (g.width != W && g.width != W + 16) || g.bpp != 32 || g.pitch < W * 4 { close(g.handle); continue; }
            // Buffer ids are reused, so the kernel's own name decides whether this is one we know.
            let mut n = sys::Flink { handle: g.handle, name: 0 };
            if let Err(e) = sys::call(&self.card, &mut n) { close(g.handle); return Err(Error::Io("the buffer's name", e)); }
            if let Some(i) = self.buffers.iter().position(|b| b.fb == p.fb && b.name == n.name) { close(g.handle); return Ok(i); }
            self.buffers.retain(|b| b.fb != p.fb);
            // From here the handle stays open on purpose: this kernel hands a closed handle's old buffer to the next export
            // that gets the same number (found with the C engine). It also logs one harmless warning when a program that
            // exported a buffer ends (drm_prime_destroy_file_private), so a refused program exports none.
            let fd = sys::export(&self.card, g.handle).map_err(io("export the buffer"))?;
            let map = sys::Map::new(fd, g.pitch as usize * g.height as usize).map_err(io("map the buffer"))?;
            self.buffers.push(Buffer { fb: p.fb, name: n.name, pitch: g.pitch as usize, map });
            return Ok(self.buffers.len() - 1);
        }
        Err(Error::WrongDevice(format!("no {W}x{H} picture on the screen (display off?)")))
    }
}

impl Display for Tablet {
    fn update(&mut self, r: Request) -> Result<Rect> {
        let at = r.at.clip().ok_or(Error::OutsidePanel(r.at))?;
        let Some((ebc, _lock)) = &self.ebc else { return Err(Error::Io("opened for looking only", std::io::ErrorKind::PermissionDenied.into())) };
        if Path::new(STOP).exists() { return Err(Error::Stopped); }
        self.marker += 1;
        // flags stay 0: nothing else was ever seen working on this panel
        let mut u = sys::EbcUpdate { top: at.y, left: at.x, width: at.w, height: at.h, wave: r.wave as u32, mode: r.mode as u32, marker: self.marker, temp: 0x1000, ..Default::default() };
        sys::call(ebc, &mut u).map_err(io("update"))?;
        Ok(at)
    }
    fn status(&mut self) -> Result<Status> { status() }
    fn picture(&mut self, f: &mut dyn FnMut(&mut Picture)) -> Result<()> {
        let i = self.on_screen()?;
        let b = &mut self.buffers[i];
        let pitch = b.pitch;
        b.map.with(|bytes| f(&mut Picture::new(bytes, pitch))).map_err(io("the picture"))
    }
    fn now(&self) -> f64 { self.start.elapsed().as_secs_f64() }
    fn wait(&mut self, seconds: f64) { std::thread::sleep(Duration::from_secs_f64(seconds)); }
}

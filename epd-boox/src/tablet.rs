// SPDX-License-Identifier: AGPL-3.0-only
//! The real panel: the screen's picture (../epd-linux) and BOOX's driver together. Needs root.
use crate::{ebc, wire::EbcUpdate, Display, Error, Result, Status};
use epd_engine::{Picture, Rect, Request, H, W};
use epd_linux::screen::{Screen, Size};
use std::{fs::{self, File, OpenOptions}, os::unix::fs::OpenOptionsExt, process::Command, time::{Duration, Instant}};

/// What the tablet calls itself (ro.product.vendor.model): this crate drives that panel only.
const MODEL: &str = "Go103";
pub(crate) const STATUS: &str = "/sys/class/sepdc/debug/status";
/// Every program that drives the panel takes it: the display engine, epdhw.
const LOCK: &str = "/data/local/tmp/panel.lock";
/// The picture Android draws for this panel; some of its buffers are 16 pixels wider.
pub(crate) const PICTURE: Size = Size { w: W, h: H, spare: 16 };

fn io(what: &'static str) -> impl FnOnce(std::io::Error) -> Error { move |e| Error::Io(what, e) }

pub fn status() -> Result<Status> {
    let text = fs::read_to_string(STATUS).map_err(io(STATUS))?;
    Status::parse(&text).ok_or(Error::Status(text))
}

/// BOOX's driver, opened for sending. The lock is let go last.
struct Panel { ebc: File, _lock: File, marker: u32 }
impl Panel {
    /// One program drives the panel: refused while another does.
    fn claim() -> Result<File> {
        let lock = OpenOptions::new().read(true).write(true).create(true).truncate(false).mode(0o600).open(LOCK).map_err(io(LOCK))?;
        if epd_linux::lock(&lock).map_err(io(LOCK))? { Ok(lock) } else { Err(Error::InUse) }
    }
    fn open(lock: File) -> Result<Panel> {
        let ebc = OpenOptions::new().read(true).write(true).open("/dev/ebc").map_err(io("/dev/ebc"))?;
        // not the numbers of the run before: the driver's log names updates by them
        let s = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
        let marker = (std::process::id().wrapping_mul(7919).wrapping_add((s % 100_000) as u32)) & 0x03ff_ffff;
        Ok(Panel { ebc, _lock: lock, marker })
    }
    /// `at`: the request's box, cut to the panel.
    fn send(&mut self, at: Rect, r: Request) -> Result<()> {
        if ebc::stopped() { return Err(Error::Stopped); }
        self.marker += 1;
        let mut u = EbcUpdate { top: at.y, left: at.x, width: at.w, height: at.h, wave: r.wave as u32, mode: r.mode as u32, marker: self.marker, temp: 0x1000, ..Default::default() };
        ebc::send(&self.ebc, &mut u).map_err(io("update"))?.map(|_| ()).ok_or(Error::OutsidePanel(r.at))
    }
}

/// Looks at the panel; drives it only when opened with `drive`.
/// `failing`: the screen could not be read last time; told once, not each time.
pub struct Tablet { screen: Screen, panel: Option<Panel>, start: Instant, failing: bool }

fn off() -> Error { Error::WrongDevice(format!("no {W}x{H} picture on the screen (display off?)")) }

impl Tablet {
    /// For looking only: /dev/ebc is not opened, updates are refused.
    pub fn look() -> Result<Tablet> {
        let mut t = Tablet::open()?;
        t.screen.showing()?.ok_or_else(off)?;
        Ok(t)
    }
    fn open() -> Result<Tablet> {
        // the program, not `epd_linux::property`: epdhw is built without Android's library
        let model = Command::new("/system/bin/getprop").arg("ro.product.vendor.model").output().map_err(io("getprop"))?.stdout;
        let model = String::from_utf8_lossy(&model).trim().to_string();
        if model != MODEL { return Err(Error::WrongDevice(format!("model {model:?}"))); }
        Ok(Tablet { screen: Screen::open(PICTURE)?, panel: None, start: Instant::now(), failing: false })
    }
    /// For driving. Refused while another program does.
    pub fn drive() -> Result<Tablet> {
        let mut t = Tablet::open()?;
        let lock = Panel::claim()?;
        t.screen.showing()?.ok_or_else(off)?;   // only now: see the note on exports in epd_linux::screen::find
        t.panel = Some(Panel::open(lock)?);
        Ok(t)
    }
}

/// For the engine: it names a buffer and touches small boxes of it many times a second.
impl Tablet {
    /// The kernel's name of the buffer on the screen; None while the display is off, or when the screen cannot be read (that is logged once).
    pub fn showing(&mut self) -> Option<u32> {
        match self.screen.showing() {
            Ok(b) => { self.failing = false; b }
            Err(e) => { if !self.failing { let _ = std::io::Write::write_all(&mut std::io::stderr(), format!("epd-boox: the screen cannot be read: {e:?}\n").as_bytes()); } self.failing = true; None }
        }
    }
    pub fn held(&self) -> Vec<u32> { self.screen.held() }
    /// A box, in step with what the graphics chip wrote and, after a change, with what the panel driver reads.
    pub fn rows(&mut self, name: u32, at: Rect, change: bool, f: &mut dyn FnMut(&mut Picture)) -> bool {
        // Also used for edits, which must cover every row.
        self.screen.part(name, at.x..at.x + at.w, at.y..at.y + at.h, change, |bytes, pitch| f(&mut Picture::new(bytes, pitch)))
    }
    /// Flush just the sampled rows, with one memory barrier per run.
    pub fn sample_rows(&mut self, name: u32, at: Rect, every: u32, f: &mut dyn FnMut(u32, &Picture)) {
        let rows = (at.y..at.y + at.h).step_by(every as usize);
        self.screen.part(name, at.x..at.x + at.w, rows.clone(), false, |bytes, pitch| {
            let picture = Picture::new(bytes, pitch);
            for y in rows { f(y, &picture); }
        });
    }
}

impl Display for Tablet {
    fn update(&mut self, r: Request) -> Result<Rect> {
        let at = r.at.clip().ok_or(Error::OutsidePanel(r.at))?;
        let Some(panel) = &mut self.panel else { return Err(Error::Io("opened for looking only", std::io::ErrorKind::PermissionDenied.into())) };
        panel.send(at, r)?;
        Ok(at)
    }
    fn status(&mut self) -> Result<Status> { status() }
    fn picture(&mut self, f: &mut dyn FnMut(&mut Picture)) -> Result<()> {
        if self.screen.picture(|bytes, pitch| f(&mut Picture::new(bytes, pitch)))? { Ok(()) } else { Err(off()) }
    }
    fn now(&self) -> f64 { self.start.elapsed().as_secs_f64() }
    fn wait(&mut self, seconds: f64) { std::thread::sleep(Duration::from_secs_f64(seconds)); }
}

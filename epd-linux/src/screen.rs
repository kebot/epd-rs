// SPDX-License-Identifier: AGPL-3.0-only
//! Which buffer the screen shows now. Android takes turns between three, and the driver reads the one on the screen.
use crate::{failed, sys, Result};
pub use crate::which::Size;
use std::{fs::{File, OpenOptions}, io, ops::Range, os::fd::{AsRawFd, OwnedFd}};
pub use sys::planes;


/// A buffer seen for the first time; its handle stays open (see `find`).
struct New { fb: u32, name: u32, height: u32, pitch: u32, fd: OwnedFd }
enum Found {
    /// The one at this place in `known`.
    Known(usize),
    New(New),
    /// No plane shows a picture of that size: the display is off.
    Nothing,
}

/// The buffer id on a plane, 0 for none.
pub fn plane_fb(card: &impl AsRawFd, plane: u32) -> io::Result<u32> {
    let mut p = sys::Plane { plane, ..Default::default() };
    sys::call(card, &mut p).map(|_| p.fb)
}

fn find(card: &impl AsRawFd, size: Size, planes: &[u32], known: &[(u32, u32)]) -> io::Result<Found> {
    let close = |handle| { let _ = sys::call(card, &mut sys::GemClose { handle, pad: 0 }); };
    for &plane in planes {
        let Ok(fb @ 1..) = plane_fb(card, plane) else { continue };
        let mut g = sys::Fb { id: fb, ..Default::default() };
        if sys::call(card, &mut g).is_err() { continue; }
        if !size.fits(g.width, g.height, g.bpp, g.pitch) { close(g.handle); continue; }
        if g.handle == 0 { return Err(io::ErrorKind::PermissionDenied.into()); }
        // Buffer ids are reused, so the kernel's own name decides whether this is one we know.
        let mut n = sys::Flink { handle: g.handle, name: 0 };
        let name = if sys::call(card, &mut n).is_ok() { n.name } else { 0 };
        if name != 0 { if let Some(i) = known.iter().position(|k| *k == (fb, name)) { close(g.handle); return Ok(Found::Known(i)); } }
        // From here the handle stays open on purpose: this kernel hands a closed handle's old buffer to the next export
        // that gets the same number (found with the C engine). It also logs one harmless warning when a program that
        // exported a buffer ends (drm_prime_destroy_file_private), so a refused program exports none.
        let fd = match sys::export(card, g.handle) { Ok(fd) => fd, Err(e) => { close(g.handle); return Err(e); } };
        return Ok(Found::New(New { fb, name, height: g.height, pitch: g.pitch, fd }));
    }
    Ok(Found::Nothing)
}

struct Buffer { fb: u32, name: u32, pitch: usize, map: sys::Map }
/// Android takes turns between three; more are left over from before.
const KEPT: usize = 6;
const CARD: &str = "/dev/dri/card0";

/// The screen, and those of its buffers that were seen.
pub struct Screen { card: File, size: Size, planes: Vec<u32>, buffers: Vec<Buffer> }
impl Screen {
    /// Looks for no buffer yet: a program that is to be refused must not export one, see `find`.
    pub fn open(size: Size) -> Result<Screen> {
        let card = OpenOptions::new().read(true).write(true).open(CARD).map_err(failed(CARD))?;
        sys::call(&card, &mut sys::ClientCap { capability: 2, value: 1 }).map_err(failed("universal planes"))?;
        let planes = sys::planes(&card).map_err(failed("planes"))?;
        Ok(Screen { card, size, planes, buffers: vec![] })
    }
    /// The buffer the screen shows now, as an index into `buffers`; None with the display off.
    fn on_screen(&mut self) -> Result<Option<usize>> {
        let known: Vec<_> = self.buffers.iter().map(|b| (b.fb, b.name)).collect();
        Ok(match find(&self.card, self.size, &self.planes, &known).map_err(failed("the screen's buffer"))? {
            Found::Known(i) => Some(i),
            Found::New(n) => {
                self.buffers.retain(|b| b.fb != n.fb);
                if self.buffers.len() >= KEPT { self.buffers.remove(0); }
                let map = sys::Map::new(n.fd, n.pitch as usize * n.height as usize).map_err(failed("map the buffer"))?;
                self.buffers.push(Buffer { fb: n.fb, name: n.name, pitch: n.pitch as usize, map });
                Some(self.buffers.len() - 1)
            }
            Found::Nothing => None,
        })
    }
    /// The kernel's name of the buffer on the screen; None with the display off.
    pub fn showing(&mut self) -> Result<Option<u32>> { Ok(self.on_screen()?.map(|i| self.buffers[i].name)) }
    /// Every buffer seen and still kept.
    pub fn held(&self) -> Vec<u32> { self.buffers.iter().map(|b| b.name).collect() }
    /// The whole picture on the screen: its bytes, and how many a row takes. False with the display off.
    pub fn picture(&mut self, f: impl FnOnce(&mut [u8], usize)) -> Result<bool> {
        let Some(i) = self.on_screen()? else { return Ok(false) };
        let b = &mut self.buffers[i];
        let pitch = b.pitch;
        b.map.with(|bytes| f(bytes, pitch)).map_err(failed("the picture"))?;
        Ok(true)
    }
    /// A box of a buffer, in step with what the graphics chip wrote and, after a change, with what the panel driver reads. `f`
    /// gets the whole buffer, and may touch only the box. False if that buffer is gone.
    pub fn part(&mut self, name: u32, x: Range<u32>, rows: impl Iterator<Item = u32> + Clone, change: bool, f: impl FnOnce(&mut [u8], usize)) -> bool {
        let Some(b) = self.buffers.iter_mut().find(|b| b.name == name) else { return false };
        let pitch = b.pitch;
        b.map.part(rows.map(|y| {
            let start = y as usize * pitch;
            start + x.start as usize * 4..start + x.end as usize * 4
        }), change, |bytes| f(bytes, pitch));
        true
    }
}

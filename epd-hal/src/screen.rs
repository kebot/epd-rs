// SPDX-License-Identifier: AGPL-3.0-only
//! Which buffer the screen shows now. Android takes turns between three, and the driver reads the one on the screen.
#![cfg_attr(not(feature = "engine"), allow(dead_code))]   // parts only the engine asks for
use crate::{sys, H, W};
use std::{io, os::fd::{AsRawFd, OwnedFd}};

pub struct New { pub plane: u32, pub fb: u32, pub name: u32, pub handle: u32, pub width: u32, pub height: u32, pub pitch: u32, pub fd: OwnedFd }
pub enum Found {
    /// The one named as `current`.
    Same,
    /// The one at this place in `known`, on this plane.
    Known(usize, u32),
    New(New),
    /// A new one, but the caller did not want it now.
    NotNow,
    /// No plane shows a picture of the panel's size: the display is off.
    Nothing,
}

/// The buffer id on a plane, 0 for none.
pub fn plane_fb(card: &impl AsRawFd, plane: u32) -> io::Result<u32> {
    let mut p = sys::Plane { plane, ..Default::default() };
    sys::call(card, &mut p).map(|_| p.fb)
}

pub fn find(card: &impl AsRawFd, planes: &[u32], known: &[(u32, u32)], current: Option<u32>, take_new: bool) -> io::Result<Found> {
    let close = |handle| { let _ = sys::call(card, &mut sys::GemClose { handle, pad: 0 }); };
    for &plane in planes {
        let Ok(fb @ 1..) = plane_fb(card, plane) else { continue };
        let mut g = sys::Fb { id: fb, ..Default::default() };
        if sys::call(card, &mut g).is_err() { continue; }
        if g.height != H || (g.width != W && g.width != W + 16) || g.bpp != 32 || g.pitch < W * 4 { close(g.handle); continue; }
        if g.handle == 0 { return Err(io::ErrorKind::PermissionDenied.into()); }
        if current == Some(fb) { close(g.handle); return Ok(Found::Same); }
        // Buffer ids are reused, so the kernel's own name decides whether this is one we know.
        let mut n = sys::Flink { handle: g.handle, name: 0 };
        let name = if sys::call(card, &mut n).is_ok() { n.name } else { 0 };
        if name != 0 { if let Some(i) = known.iter().position(|k| *k == (fb, name)) { close(g.handle); return Ok(Found::Known(i, plane)); } }
        if !take_new { close(g.handle); return Ok(Found::NotNow); }
        // From here the handle stays open on purpose: this kernel hands a closed handle's old buffer to the next export
        // that gets the same number (found with the C engine). It also logs one harmless warning when a program that
        // exported a buffer ends (drm_prime_destroy_file_private), so a refused program exports none.
        let fd = match sys::export(card, g.handle) { Ok(fd) => fd, Err(e) => { close(g.handle); return Err(e); } };
        return Ok(Found::New(New { plane, fb, name, handle: g.handle, width: g.width, height: g.height, pitch: g.pitch, fd }));
    }
    Ok(Found::Nothing)
}

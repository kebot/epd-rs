// SPDX-License-Identifier: AGPL-3.0-only
//! The kernel calls. All `unsafe` of this crate is in this file and in engine.rs. Layouts are checked against the kernel's numbers below.
#![cfg_attr(not(feature = "engine"), allow(dead_code))]   // parts only the engine asks for
use crate::wire::EbcUpdate;
use std::{fs::File, io, os::fd::{AsRawFd, FromRawFd, OwnedFd}, ptr::NonNull};

#[repr(C)] #[derive(Default)] pub struct ClientCap { pub capability: u64, pub value: u64 }
#[repr(C)] #[derive(Default)] pub struct PlaneRes { pub ids: u64, pub count: u32, pad: u32 }
#[repr(C)] #[derive(Default)] pub struct Plane { pub plane: u32, pub crtc: u32, pub fb: u32, pub possible: u32, pub gamma: u32, pub count_formats: u32, pub formats: u64 }
#[repr(C)] #[derive(Default)] pub struct Fb { pub id: u32, pub width: u32, pub height: u32, pub pitch: u32, pub bpp: u32, pub depth: u32, pub handle: u32 }
/// drm_mode_crtc: the picture it shows is all that is read here.
#[repr(C)] pub struct Crtc { connectors: u64, count: u32, pub crtc: u32, pub fb: u32, rest: [u32; 21] }
impl Crtc { pub fn new(crtc: u32) -> Crtc { Crtc { connectors: 0, count: 0, crtc, fb: 0, rest: [0; 21] } } }
#[repr(C)] #[derive(Default)] pub struct Prime { pub handle: u32, pub flags: u32, pub fd: i32 }
#[repr(C)] #[derive(Default)] pub struct GemClose { pub handle: u32, pub pad: u32 }
#[repr(C)] #[derive(Default)] pub struct Flink { pub handle: u32, pub name: u32 }
#[repr(C)] #[derive(Default)] pub struct DmaSync { pub flags: u64 }

/// A call's argument and its number.
///
/// # Safety
/// `NUMBER` must be a call that reads and writes no more than this type, and no pointer in it that is not valid.
pub unsafe trait Call { const NUMBER: u32; }
const fn iowr(kind: u8, n: u32, size: usize) -> u32 { 3 << 30 | (size as u32) << 16 | (kind as u32) << 8 | n }
const fn iow(kind: u8, n: u32, size: usize) -> u32 { 1 << 30 | (size as u32) << 16 | (kind as u32) << 8 | n }
macro_rules! call { ($($t:ty = $n:expr;)*) => { $(unsafe impl Call for $t { const NUMBER: u32 = $n; })* } }
call! {
    EbcUpdate = 0x700c;
    ClientCap = iow(b'd', 0x0d, size_of::<ClientCap>());
    Plane = iowr(b'd', 0xb6, size_of::<Plane>());
    Crtc = iowr(b'd', 0xa1, size_of::<Crtc>());
    Fb = iowr(b'd', 0xad, size_of::<Fb>());
    Prime = iowr(b'd', 0x2d, size_of::<Prime>());
    GemClose = iow(b'd', 0x09, size_of::<GemClose>());
    Flink = iowr(b'd', 0x0a, size_of::<Flink>());
    DmaSync = iow(b'b', 0, size_of::<DmaSync>());
}
const PLANE_RES: u32 = iowr(b'd', 0xb5, size_of::<PlaneRes>());

fn raw<T>(f: &impl AsRawFd, number: u32, arg: &mut T) -> io::Result<i32> {
    // SAFETY: only reached through `call` (the type belongs to the number) and `planes`.
    let r = unsafe { libc::ioctl(f.as_raw_fd(), number as _, arg as *mut T) };
    if r < 0 { Err(io::Error::last_os_error()) } else { Ok(r) }
}
pub fn call<T: Call>(f: &impl AsRawFd, arg: &mut T) -> io::Result<i32> { raw(f, T::NUMBER, arg) }

pub fn planes(card: &impl AsRawFd) -> io::Result<Vec<u32>> {
    let mut ids = [0u32; 64];
    let mut r = PlaneRes::default();
    raw(card, PLANE_RES, &mut r)?;   // the count alone: ids is null and count 0
    r = PlaneRes { ids: ids.as_mut_ptr() as u64, count: r.count.min(64), pad: 0 };
    raw(card, PLANE_RES, &mut r)?;   // the kernel writes no more ids than count
    Ok(ids[..r.count.min(64) as usize].to_vec())
}

/// The buffer behind a handle as a file descriptor that can be mapped.
pub fn export(card: &impl AsRawFd, handle: u32) -> io::Result<OwnedFd> {
    let mut p = Prime { handle, flags: (libc::O_CLOEXEC | libc::O_RDWR) as u32, fd: -1 };
    call(card, &mut p)?;
    // SAFETY: the kernel has just opened it for us, and nobody else knows it.
    Ok(unsafe { OwnedFd::from_raw_fd(p.fd) })
}

/// Maps a shared buffer; if it cannot be written, for reading. Says which. The caller unmaps it.
pub fn map(fd: &impl AsRawFd, len: usize) -> io::Result<(NonNull<u8>, bool)> {
    for (prot, writable) in [(libc::PROT_READ | libc::PROT_WRITE, true), (libc::PROT_READ, false)] {
        // SAFETY: a fresh mapping at an address the kernel chooses.
        let p = unsafe { libc::mmap(std::ptr::null_mut(), len, prot, libc::MAP_SHARED, fd.as_raw_fd(), 0) };
        if p != libc::MAP_FAILED { return Ok((NonNull::new(p.cast()).expect("mmap gave null"), writable)); }
    }
    Err(io::Error::last_os_error())
}

pub const SYNC_READ: u64 = 1;
pub const SYNC_WRITE: u64 = 2;
pub const SYNC_END: u64 = 4;
/// Brings the processor's cache in step before (and, with SYNC_END, after) touching a shared buffer.
pub fn sync(fd: &impl AsRawFd, flags: u64) -> io::Result<()> { call(fd, &mut DmaSync { flags }).map(|_| ()) }

/// A buffer shared with the compositor, mapped for reading and writing.
pub struct Map { at: NonNull<u8>, len: usize, fd: OwnedFd }
impl Map {
    pub fn new(fd: OwnedFd, len: usize) -> io::Result<Map> {
        let (at, writable) = map(&fd, len)?;
        let m = Map { at, len, fd };
        if writable { Ok(m) } else { Err(io::ErrorKind::PermissionDenied.into()) }
    }
    /// The bytes, the processor's cache brought in step before and after: without it a reused buffer reads as its old picture.
    pub fn with(&mut self, f: impl FnOnce(&mut [u8])) -> io::Result<()> {
        sync(&self.fd, SYNC_READ | SYNC_WRITE)?;
        // SAFETY: mapped for `len` bytes until drop; `&mut self` keeps us to one slice at a time. The compositor can write to
        // the same memory meanwhile: bytes have no invalid value, and a torn picture is the driver's own risk as well.
        f(unsafe { std::slice::from_raw_parts_mut(self.at.as_ptr(), self.len) });
        sync(&self.fd, SYNC_READ | SYNC_WRITE | SYNC_END)
    }
}
impl Map {
    /// Only part of the bytes, for small boxes: the sync call above works on the whole buffer. The kernel's sync does nothing
    /// for these buffers as far as was seen (C engine, 2026-10-18), so the cache's own lines are written out and dropped here,
    /// before a look (the graphics chip wrote past the cache) and after a change. `pieces`: the bytes looked at or changed.
    pub fn part(&mut self, pieces: impl Iterator<Item = std::ops::Range<usize>> + Clone, change: bool, f: impl FnOnce(&mut [u8])) {
        let (from, len) = (self.at.as_ptr() as usize, self.len);
        let flush_all = || flush(pieces.clone().map(|b| from + b.start.min(len)..from + b.end.min(len)));
        flush_all();
        // SAFETY: as in `with`.
        f(unsafe { std::slice::from_raw_parts_mut(self.at.as_ptr(), self.len) });
        if change { flush_all(); }
    }
}
#[cfg(target_arch = "aarch64")]
fn flush(pieces: impl Iterator<Item = std::ops::Range<usize>>) {
    // SAFETY: cleans and drops cache lines of our own mapping; no value changes. Android lets programs do this.
    unsafe {
        for piece in pieces {
            for line in (piece.start & !63..piece.end).step_by(64) { std::arch::asm!("dc civac, {}", in(reg) line, options(nostack, preserves_flags)); }
        }
        std::arch::asm!("dsb sy", options(nostack, preserves_flags));
    }
}
#[cfg(not(target_arch = "aarch64"))]
fn flush(_: impl Iterator<Item = std::ops::Range<usize>>) {}
impl Drop for Map {
    // SAFETY: our own mapping, unmapped once.
    fn drop(&mut self) { unsafe { libc::munmap(self.at.as_ptr().cast(), self.len); } }
}

/// One program drives the panel: the lock the C engine and go103-panel take too. False if another has it.
pub fn lock(f: &File) -> io::Result<bool> {
    // SAFETY: no memory involved.
    if unsafe { libc::flock(f.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } == 0 { return Ok(true); }
    let e = io::Error::last_os_error();
    if e.raw_os_error() == Some(libc::EWOULDBLOCK) { Ok(false) } else { Err(e) }
}

/// Seconds on the clock the kernel stamps input events with (once told to).
pub fn monotonic() -> f64 {
    let mut t = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    // SAFETY: `t` is ours.
    unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut t) };
    t.tv_sec as f64 + t.tv_nsec as f64 / 1e9
}
/// Waits until one of the files has something to read, or this long.
pub fn wait(files: &[&File], seconds: f64) {
    let mut p: Vec<_> = files.iter().map(|f| libc::pollfd { fd: f.as_raw_fd(), events: libc::POLLIN, revents: 0 }).collect();
    let t = libc::timespec { tv_sec: seconds as _, tv_nsec: ((seconds % 1.0) * 1e9) as _ };
    // SAFETY: the list and its length belong together.
    unsafe { libc::ppoll(p.as_mut_ptr(), p.len() as _, &t, std::ptr::null()) };
}
/// Fills `out` from an input device; how many bytes the kernel gave.
pub fn input_call(f: &File, n: u32, out: &mut [u8]) -> io::Result<usize> {
    let number = 2 << 30 | (out.len() as u32) << 16 | (b'E' as u32) << 8 | n;
    // SAFETY: the number carries the length of `out`, and these calls (EVIOCG...) write no more than that.
    let r = unsafe { libc::ioctl(f.as_raw_fd(), number as _, out.as_mut_ptr()) };
    if r < 0 { Err(io::Error::last_os_error()) } else { Ok(r as usize) }
}
pub fn input_clock_monotonic(f: &File) -> io::Result<()> {
    let clock: libc::c_int = libc::CLOCK_MONOTONIC;
    // SAFETY: EVIOCSCLOCKID reads one int.
    let r = unsafe { libc::ioctl(f.as_raw_fd(), iow(b'E', 0xa0, 4) as _, &clock) };
    if r < 0 { Err(io::Error::last_os_error()) } else { Ok(()) }
}
/// An Android property, or empty.
#[cfg(target_os = "android")]
pub fn property(name: &std::ffi::CStr) -> String {
    let mut v = [0u8; 92];
    // SAFETY: PROP_VALUE_MAX is 92, the closing zero included.
    let n = unsafe { libc::__system_property_get(name.as_ptr(), v.as_mut_ptr().cast()) };
    String::from_utf8_lossy(&v[..n.clamp(0, 91) as usize]).into_owned()
}
#[cfg(not(target_os = "android"))]
pub fn property(_: &std::ffi::CStr) -> String { String::new() }

// Checked while building for the tablet: a wrong layout does not compile. The numbers are the kernel's (drm.h, dma-buf.h).
const _: () = {
    assert!(size_of::<EbcUpdate>() == 72);
    assert!(std::mem::offset_of!(EbcUpdate, wave) == 16 && std::mem::offset_of!(EbcUpdate, temp) == 28 && std::mem::offset_of!(EbcUpdate, alt) == 44);
    assert!(PLANE_RES == 0xc010_64b5 && Plane::NUMBER == 0xc020_64b6 && Crtc::NUMBER == 0xc068_64a1 && Fb::NUMBER == 0xc01c_64ad && Prime::NUMBER == 0xc00c_642d);
    assert!(GemClose::NUMBER == 0x4008_6409 && Flink::NUMBER == 0xc008_640a && ClientCap::NUMBER == 0x4010_640d && DmaSync::NUMBER == 0x4008_6200);
};

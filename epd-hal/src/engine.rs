// SPDX-License-Identifier: AGPL-3.0-only
//! What the display engine (epdbridge.c) calls on the Go 10.3 in place of its own driver code, as C functions.
//! Declared in ../epdbridge/cleanbuild/rust_driver.h; the two must agree. Failures are -1 with errno, as the C code had it.
use crate::{screen::{self, Found}, sys, tablet, wire::EbcUpdate, Status};
use std::{ffi::{c_char, c_int, CStr}, io, os::fd::{BorrowedFd, IntoRawFd}, path::Path, slice};

fn fail(e: io::Error) -> c_int {
    // SAFETY: bionic's errno, this thread's own.
    unsafe { *libc::__errno() = e.raw_os_error().unwrap_or(libc::EIO) };
    -1
}
/// # Safety
/// `fd` must be open for the length of the call.
unsafe fn borrow<'a>(fd: c_int) -> io::Result<BorrowedFd<'a>> {
    if fd < 0 { Err(io::Error::from_raw_os_error(libc::EBADF)) } else { Ok(unsafe { BorrowedFd::borrow_raw(fd) }) }
}

/// Sends one update, made safe first (the caller sees the changes). 0: taken, or nothing to send.
/// # Safety
/// `ebc` open, `u` a valid ebc_update nobody else uses meanwhile.
#[no_mangle]
pub unsafe extern "C" fn epd_rs_send(ebc: c_int, u: *mut EbcUpdate) -> c_int {
    if Path::new(tablet::STOP).exists() { return 0; }
    let (fd, u) = match unsafe { borrow(ebc) } { Ok(fd) => (fd, unsafe { &mut *u }), Err(e) => return fail(e) };
    if !u.make_safe() { return 0; }
    sys::call(&fd, u).unwrap_or_else(fail)
}

/// The driver's status text with a closing zero; its length, or -1.
/// # Safety
/// `out` has room for `n` bytes.
#[no_mangle]
pub unsafe extern "C" fn epd_rs_status(out: *mut u8, n: usize) -> c_int {
    use std::io::Read;
    if n < 2 { return -1; }
    let out = unsafe { slice::from_raw_parts_mut(out, n) };
    match std::fs::File::open(tablet::STATUS).and_then(|mut f| f.read(&mut out[..n - 1])) {
        Ok(k) if k > 0 => { out[k] = 0; k as c_int }
        Ok(_) => -1,
        Err(e) => fail(e),
    }
}

/// The frame counter out of a status text, or -1.
/// # Safety
/// `text` ends with a zero.
#[no_mangle]
pub unsafe extern "C" fn epd_rs_frames(text: *const c_char) -> i64 {
    unsafe { CStr::from_ptr(text) }.to_str().ok().and_then(Status::parse).map_or(-1, |s| s.frames as i64)
}

/// The planes of the display; how many, or -1.
/// # Safety
/// `card` open, `out` has room for `max`.
#[no_mangle]
pub unsafe extern "C" fn epd_rs_planes(card: c_int, out: *mut u32, max: u32) -> c_int {
    match unsafe { borrow(card) }.and_then(|c| sys::planes(&c)) {
        Ok(ids) => { let n = ids.len().min(max as usize); unsafe { slice::from_raw_parts_mut(out, n) }.copy_from_slice(&ids[..n]); n as c_int }
        Err(e) => fail(e),
    }
}

/// The buffer on a plane (`crtc` 0) or a crtc (1): its id, 0 for none, -1 failed.
/// # Safety
/// `card` open.
#[no_mangle]
pub unsafe extern "C" fn epd_rs_shown(card: c_int, id: u32, crtc: c_int) -> i64 {
    let r = unsafe { borrow(card) }.and_then(|c| if crtc == 0 { screen::plane_fb(&c, id) } else { let mut m = sys::Crtc::new(id); sys::call(&c, &mut m).map(|_| m.fb) });
    r.map_or_else(|e| fail(e) as i64, |fb| fb as i64)
}

#[repr(C)]
pub struct Known { pub fb: u32, pub name: u32 }
#[repr(C)]
pub struct Screen {
    pub known: c_int, pub plane: u32, pub fb: u32, pub name: u32, pub handle: u32,
    pub width: u32, pub height: u32, pub pitch: u32, pub dmabuf: c_int, pub writable: c_int, pub map: *mut u8, pub len: usize,
}

/// The buffer on the screen: 0 still `current`, 1 `known[out.known]`, 2 a new one, mapped, the caller's to unmap and close,
/// 3 a new one that was not wanted now (`take_new` 0), 4 none, -1 failed.
/// # Safety
/// `card` open, `planes` and `known` of the given lengths, `out` valid.
#[no_mangle]
pub unsafe extern "C" fn epd_rs_screen(card: c_int, planes: *const u32, n_planes: u32, known: *const Known, n_known: u32, current: u32, take_new: c_int, out: *mut Screen) -> c_int {
    let (planes, known, out) = unsafe { (slice::from_raw_parts(planes, n_planes as usize), slice::from_raw_parts(known, n_known as usize), &mut *out) };
    let known: Vec<_> = known.iter().map(|k| (k.fb, k.name)).collect();
    let found = unsafe { borrow(card) }.and_then(|c| screen::find(&c, planes, &known, (current != 0).then_some(current), take_new != 0));
    match found {
        Ok(Found::Same) => 0,
        Ok(Found::Known(i, plane)) => { out.known = i as c_int; out.plane = plane; 1 }
        Ok(Found::New(b)) => {
            let len = b.pitch as usize * b.height as usize;
            let (at, writable) = match sys::map(&b.fd, len) { Ok(m) => m, Err(e) => return fail(e) };
            *out = Screen { known: -1, plane: b.plane, fb: b.fb, name: b.name, handle: b.handle, width: b.width, height: b.height, pitch: b.pitch,
                dmabuf: b.fd.into_raw_fd(), writable: writable as c_int, map: at.as_ptr(), len };
            2
        }
        Ok(Found::NotNow) => 3,
        Ok(Found::Nothing) => 4,
        Err(e) => fail(e),
    }
}

/// Before (`start` 1) and after (0) touching a mapped buffer.
/// # Safety
/// `dmabuf` open.
#[no_mangle]
pub unsafe extern "C" fn epd_rs_sync(dmabuf: c_int, start: c_int, write: c_int) -> c_int {
    let flags = if start != 0 { 0 } else { sys::SYNC_END } | if write != 0 { sys::SYNC_WRITE } else { sys::SYNC_READ };
    unsafe { borrow(dmabuf) }.and_then(|d| sys::sync(&d, flags)).map_or_else(fail, |_| 0)
}

// SPDX-License-Identifier: AGPL-3.0-only
//! /dev/ebc: the one call that sends an update.
use crate::wire::EbcUpdate;
use std::{io, os::fd::AsRawFd, path::Path};

const STOP: &str = "/data/local/tmp/panel.stop";
/// The owner's stop file is there: nothing is to be sent. Each caller asks before `send`, and has its own answer.
pub fn stopped() -> bool { Path::new(STOP).exists() }

/// Makes the update safe and sends it; the caller sees the changes. None: nothing of the box is on the panel, nothing was sent.
pub fn send(ebc: &impl AsRawFd, u: &mut EbcUpdate) -> io::Result<Option<i32>> {
    if !u.make_safe() { return Ok(None); }
    // SAFETY: the driver reads and writes one mxcfb_update_data, whose layout is checked in wire.rs.
    let r = unsafe { libc::ioctl(ebc.as_raw_fd(), 0x700c as _, u as *mut EbcUpdate) };
    if r < 0 { Err(io::Error::last_os_error()) } else { Ok(Some(r)) }
}

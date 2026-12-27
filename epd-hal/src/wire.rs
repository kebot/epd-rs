// SPDX-License-Identifier: AGPL-3.0-only
//! The update as the driver takes it, and the rules every update of this panel goes through.
use crate::Rect;

/// Freescale's mxcfb_update_data, ioctl 0x700c.
#[repr(C)]
#[derive(Clone, Default, Debug, PartialEq, Eq)]
pub struct EbcUpdate {
    pub top: u32, pub left: u32, pub width: u32, pub height: u32,
    pub wave: u32, pub mode: u32, pub marker: u32,
    /// Degrees, or 0x1000: the driver reads its sensor.
    pub temp: i32,
    pub flags: u32, pub dither: i32, pub quant_bit: i32, pub alt: [u32; 7],
}

impl EbcUpdate {
    /// Leaves only what was seen working on this glass: waveforms 1, 2 and 4 (anything else becomes 2), no flags, the box cut
    /// to the panel. False if nothing of the box is left, and then it is not to be sent.
    pub fn make_safe(&mut self) -> bool {
        if ![1, 2, 4].contains(&self.wave) { self.wave = 2; }
        self.mode = self.mode.min(1);
        (self.flags, self.dither, self.quant_bit, self.alt) = (0, 0, 0, [0; 7]);
        let Some(r) = (Rect { x: self.left, y: self.top, w: self.width, h: self.height }).clip() else { return false };
        (self.width, self.height) = (r.w, r.h);
        true
    }
}

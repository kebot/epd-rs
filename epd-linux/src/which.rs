// SPDX-License-Identifier: AGPL-3.0-only
//! Which device is the pen, which the touch screen, and which buffer is the picture: plain choices, tested on any computer.

pub const X: u16 = 0; pub const Y: u16 = 1; pub const PRESSURE: u16 = 0x18; pub const MT_X: u16 = 0x35; pub const MT_Y: u16 = 0x36;
pub const TOUCH: u16 = 0x14a; pub const TOOL_PEN: u16 = 0x140; pub const TOOL_RUBBER: u16 = 0x141; pub const TOOL_BRUSH: u16 = 0x142;

/// Is bit `n` set in a bitmap the kernel gave?
pub fn bit(bits: &[u8], n: u16) -> bool { bits.get(n as usize / 8).is_some_and(|b| b >> (n % 8) & 1 == 1) }

#[derive(Clone, Copy, Debug, PartialEq)]
/// A device the engine reads.
pub enum Kind { Pen, Touch }
/// What a device is, by the keys and the axes it says it has: a pen gives one point with pressure, a touch screen many.
pub fn kind(keys: &[u8], axes: &[u8]) -> Option<Kind> {
    let pen = bit(axes, X) && bit(axes, Y) && bit(axes, PRESSURE) && !bit(axes, MT_X) && bit(keys, TOUCH) && (bit(keys, TOOL_PEN) || bit(keys, TOOL_BRUSH));
    if pen { Some(Kind::Pen) } else if bit(axes, MT_X) && bit(axes, MT_Y) { Some(Kind::Touch) } else { None }
}

/// The picture looked for, in pixels of 32 bits. Its buffer may be `spare` pixels wider.
#[derive(Clone, Copy, Debug)]
pub struct Size { pub w: u32, pub h: u32, pub spare: u32 }
impl Size {
    /// Is this buffer the picture looked for? Others on the screen (the cursor, a video) are let be.
    pub fn fits(&self, width: u32, height: u32, bpp: u32, pitch: u32) -> bool { height == self.h && (width == self.w || width == self.w + self.spare) && bpp == 32 && pitch >= self.w * 4 }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn bits(on: &[u16]) -> [u8; 96] { let mut b = [0; 96]; for &n in on { b[n as usize / 8] |= 1 << (n % 8); } b }
    #[test]
    fn pen_touch_or_neither() {
        let pen = (bits(&[TOUCH, TOOL_PEN]), bits(&[X, Y, PRESSURE]));
        assert_eq!(kind(&pen.0, &pen.1), Some(Kind::Pen));
        assert_eq!(kind(&bits(&[TOUCH, TOOL_BRUSH]), &pen.1), Some(Kind::Pen));
        assert_eq!(kind(&bits(&[TOUCH]), &pen.1), None, "no pen tool: a tablet's buttons, say");
        assert_eq!(kind(&pen.0, &bits(&[X, Y])), None, "no pressure");
        assert_eq!(kind(&bits(&[TOUCH]), &bits(&[X, Y, PRESSURE, MT_X, MT_Y])), Some(Kind::Touch));
        assert_eq!(kind(&pen.0, &bits(&[X, Y, PRESSURE, MT_X, MT_Y])), Some(Kind::Touch), "many points: a touch screen, whatever its keys");
        assert_eq!(kind(&[0; 96], &bits(&[MT_X])), None);
    }
    #[test]
    fn the_picture_and_not_another() {
        let size = Size { w: 2480, h: 1860, spare: 16 };
        assert!(size.fits(2480, 1860, 32, 2480 * 4));
        assert!(size.fits(2496, 1860, 32, 2496 * 4), "16 spare pixels");
        assert!(!size.fits(2488, 1860, 32, 2488 * 4));
        assert!(!size.fits(2480, 1859, 32, 2480 * 4));
        assert!(!size.fits(2480, 1860, 16, 2480 * 4), "not 32 bits a pixel");
        assert!(!size.fits(2480, 1860, 32, 2480 * 2), "rows too short");
    }
}

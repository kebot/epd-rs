// SPDX-License-Identifier: AGPL-3.0-only
//! The update as the driver takes it, and the rules every update of this panel goes through.
use epd_engine::Rect;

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

// The driver's layout, checked on every computer that builds this: a wrong one does not compile.
const _: () = {
    assert!(size_of::<EbcUpdate>() == 72);
    assert!(std::mem::offset_of!(EbcUpdate, wave) == 16 && std::mem::offset_of!(EbcUpdate, temp) == 28 && std::mem::offset_of!(EbcUpdate, alt) == 44);
};

#[cfg(test)]
mod tests {
    use super::*;
    use epd_engine::{H, W};

    /// The rule as BookedOS's C engine had it (send_clip), which the Go 10.3 ran for months: the reference.
    fn c_rule(u: &EbcUpdate) -> Option<(u32, u32, u32, u32, u32, u32)> {
        let wave = if [1, 2, 4].contains(&u.wave) { u.wave } else { 2 };
        let mode = u.mode.min(1);
        if u.left >= W || u.top >= H || u.width == 0 || u.height == 0 { return None; }
        Some((u.left, u.top, u.width.min(W - u.left), u.height.min(H - u.top), wave, mode))
    }

    #[test]
    fn what_may_be_sent() {
        let mut u = EbcUpdate { left: 2400, top: 1800, width: 500, height: 500, wave: 3, mode: 2, marker: 7, temp: 0x1000, flags: 0x10000, dither: 1, quant_bit: 7, alt: [9; 7] };
        assert!(u.make_safe());
        assert_eq!(u, EbcUpdate { left: 2400, top: 1800, width: 80, height: 60, wave: 2, mode: 1, marker: 7, temp: 0x1000, ..Default::default() });
        for (l, t, w, h) in [(W, 0, 1, 1), (0, H, 1, 1), (0, 0, 0, 1), (0, 0, 1, 0)] {
            assert!(!EbcUpdate { left: l, top: t, width: w, height: h, wave: 2, ..Default::default() }.make_safe(), "{l} {t} {w} {h}");
        }
        for w in [1, 2, 4] { let mut u = EbcUpdate { width: 1, height: 1, wave: w, ..Default::default() }; assert!(u.make_safe() && u.wave == w); }
    }

    #[test]
    fn as_the_c_engine_had_it() {
        let mut seed = 1u64;
        let mut next = |edges: &[u32]| {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            let r = (seed >> 33) as u32;
            match r % 16 { 0..=2 => edges[(r / 16) as usize % edges.len()], 3 => r.wrapping_mul(2654435761), _ => r / 16 % 2600 }
        };
        let (mut sent, mut refused) = (0, 0);
        for _ in 0..200_000 {
            let edge = [0, 1, H - 1, H, H + 1, W - 1, W, W + 1, u32::MAX];
            let u = EbcUpdate { left: next(&edge), top: next(&edge), width: next(&edge), height: next(&edge), wave: next(&[0, 1, 2, 3, 4, 5, 8]), mode: next(&[0, 1, 2]),
                marker: 7, temp: 0x1000, flags: next(&[0, 0x10000]), dither: 1, quant_bit: 7, alt: [9; 7] };
            let mut r = u.clone();
            let ok = r.make_safe();
            match c_rule(&u) {
                None => { assert!(!ok, "{u:?}"); refused += 1; }
                Some((left, top, width, height, wave, mode)) => {
                    assert!(ok, "{u:?}");
                    assert_eq!(r, EbcUpdate { left, top, width, height, wave, mode, marker: 7, temp: 0x1000, ..Default::default() }, "{u:?}");
                    sent += 1;
                }
            }
        }
        assert!(sent > 50_000 && refused > 20_000, "one-sided: {sent} sent, {refused} refused");
    }
}

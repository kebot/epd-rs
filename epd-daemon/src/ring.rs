// SPDX-License-Identifier: AGPL-3.0-only
//! `epd_ring`: 256 places an app fills in turn with boxes it wants shown, and `epd_page`, its own picture of such a box. Both are
//! files of the app; it writes `head`, we write how far we have read, so nothing is lost or done twice when either starts anew.
use crate::on_panel;
use epd_engine::Rect;

const MAGIC: u32 = 0x5244_5045;   // "EPDR"
const PLACES: u32 = 256;
pub const HEADER: usize = 16;
pub const SIZE: usize = HEADER + PLACES as usize * 12;
/// Where our own mark is in the file.
pub const MARK_AT: u64 = 12;
/// An app that comes to the front: where to go on. No more than 32 old requests are caught up with.
pub fn go_on(head: u32, mark: u32) -> u32 { if head.wrapping_sub(mark) > 32 { head.wrapping_sub(32) } else { mark } }
/// Where to read on from, while the ring is open: the mark, unless `head` is more than the ring holds past it (the app
/// started its ring over): then as for an app that comes to the front.
pub fn read_on(head: u32, mark: u32) -> u32 { if head.wrapping_sub(mark) > PLACES { go_on(head, mark) } else { mark } }

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Wish {
    /// At once, in black and white.
    Fast(Rect),
    /// The app's finished stroke: once the pen rests.
    Dry(Rect),
    Greys { at: Rect, full: bool, /** It is in `epd_page`. */ picture: bool },
}

fn word(b: &[u8], i: usize) -> u32 { u32::from_le_bytes(b[i..i + 4].try_into().unwrap()) }
fn half(b: &[u8], i: usize) -> u32 { u16::from_le_bytes([b[i], b[i + 1]]) as u32 }

/// `head` and our mark, if it is a ring.
pub fn header(b: &[u8]) -> Option<(u32, u32)> { (b.len() >= HEADER && word(b, 0) == MAGIC).then(|| (word(b, 8), word(b, 12))) }
/// Everything between `mark` and `head`.
pub fn wishes(b: &[u8], head: u32, mark: u32) -> Vec<Wish> {
    if b.len() < SIZE { return vec![]; }
    let n = head.wrapping_sub(mark).min(PLACES);
    (0..n).map(|i| head.wrapping_sub(n - i) % PLACES).filter_map(|i| {
        let s = &b[HEADER + i as usize * 12..][..12];
        let at = on_panel(half(s, 0), half(s, 2), half(s, 4), half(s, 6))?;
        let (wave, flags) = (s[8], s[9]);
        // waves 0, 1 and 4 are the pen's own black and white; flag 4 asks for a clean box
        Some(if flags & 4 == 0 && matches!(wave, 0 | 1 | 4) { Wish::Fast(at) } else if flags & 2 != 0 { Wish::Dry(at) } else { Wish::Greys { at, full: flags & 1 != 0, picture: flags & 16 != 0 } })
    }).collect()
}

/// The app's picture, turned as the panel is, a grey byte a pixel; None unless it is of exactly this box.
pub fn picture(b: &[u8], at: Rect) -> Option<Vec<u8>> {
    if b.len() < 16 || &b[..4] != b"EPDP" || word(b, 4) != 1 { return None; }
    let (w, h) = (half(b, 12), half(b, 14));
    if on_panel(half(b, 8), half(b, 10), w, h)? != at || (at.w, at.h) != (h, w) { return None; }
    let px = b[16..].get(..(w * h * 4) as usize)?;
    let mut out = Vec::with_capacity((w * h) as usize);
    for y in 0..at.h { for x in 0..at.w { let i = ((x * w + w - 1 - y) * 4) as usize; out.push(((px[i] as u32 + 2 * px[i + 1] as u32 + px[i + 2] as u32) / 4) as u8); } }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn ring(slots: &[(u16, u16, u16, u16, u8, u8)], head: u32, mark: u32) -> Vec<u8> {
        let mut b = vec![0; SIZE];
        for (i, v) in [MAGIC, 1, head, mark].iter().enumerate() { b[i * 4..i * 4 + 4].copy_from_slice(&v.to_le_bytes()); }
        for (i, s) in slots.iter().enumerate() {
            let at = HEADER + (mark as usize + i) % 256 * 12;
            for (k, v) in [s.0, s.1, s.2, s.3].iter().enumerate() { b[at + k * 2..at + k * 2 + 2].copy_from_slice(&v.to_le_bytes()); }
            (b[at + 8], b[at + 9]) = (s.4, s.5);
        }
        b
    }
    const AT: Rect = Rect { x: 0, y: 1850, w: 20, h: 10 };
    #[test]
    fn wishes_in_turn_over_the_end_of_the_ring() {
        let b = ring(&[(0, 0, 10, 20, 1, 0), (0, 0, 10, 20, 2, 2), (0, 0, 0, 0, 2, 8), (0, 0, 10, 20, 2, 17)], 258, 254);
        assert_eq!(header(&b), Some((258, 254)));
        assert_eq!(wishes(&b, 258, 254), [Wish::Fast(AT), Wish::Dry(AT), Wish::Greys { at: AT, full: true, picture: true }]);
        assert_eq!(wishes(&b, 258, 258), []);
        assert_eq!((go_on(258, 254), go_on(500, 254), go_on(3, 4)), (254, 468, u32::MAX - 28));
        assert_eq!((read_on(400, 254), read_on(510, 254), read_on(511, 254), read_on(5, 900)), (254, 254, 479, 5u32.wrapping_sub(32)), "a burst is read whole; a ring started over is not read again");
        assert_eq!(header(&[0; SIZE]), None);
        assert_eq!(wishes(&b[..100], 258, 254), []);
    }
    #[test]
    fn a_picture_is_turned() {
        // two across, three down, as the tablet is held
        let mut b = b"EPDP".to_vec();
        b.extend(1u32.to_le_bytes());
        for v in [0u16, 0, 2, 3] { b.extend(v.to_le_bytes()); }
        for g in [1u8, 2, 3, 4, 5, 6] { b.extend([g, g, g, 255]); }
        let at = on_panel(0, 0, 2, 3).unwrap();
        assert_eq!(picture(&b, at), Some(vec![2, 4, 6, 1, 3, 5]));   // the right edge is the panel's first row
        assert_eq!(picture(&b, Rect { x: 1, ..at }), None);
        assert_eq!(picture(&b[..30], at), None);
        b[4] = 2; assert_eq!(picture(&b, at), None);
    }
}

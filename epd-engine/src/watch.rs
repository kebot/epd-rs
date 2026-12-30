// SPDX-License-Identifier: AGPL-3.0-only
//! What changed on the screen, by the mean brightness of each 8 x 8 block against the last picture looked at.
use crate::area::{Cells, BLOCK, BLOCKS_X, BLOCKS_Y};
use crate::{Picture, Rect, H, W};
use std::ops::Range;

const N: usize = BLOCKS_X * BLOCKS_Y;
/// A smaller step than this is noise.
const STEP: u8 = 6;

/// The blocks that changed.
#[derive(Clone)]
pub struct Changed { seen: Vec<bool>, pub count: usize, pub round: Option<Cells> }
impl Default for Changed { fn default() -> Self { Changed { seen: vec![false; N], count: 0, round: None } } }
impl Changed {
    pub fn has(&self, x: usize, y: usize) -> bool { self.seen[y * BLOCKS_X + x] }
    pub fn add(&mut self, x: usize, y: usize) {
        self.seen[y * BLOCKS_X + x] = true;
        self.count += 1;
        self.round = Some(self.round.map_or(Cells::one(x, y), |r| r.join(Cells::one(x, y))));
    }
}

pub struct Watch { known: Vec<u8> }
impl Default for Watch { fn default() -> Self { Self::new() } }
/// The mean brightness of each block of a row.
fn means(p: &Picture, by: usize) -> [u8; BLOCKS_X] {
    let mut sum = [0u32; BLOCKS_X];
    let ys = by as u32 * BLOCK..((by as u32 + 1) * BLOCK).min(H);
    for y in ys.clone() {
        for (s, block) in sum.iter_mut().zip(p.row(0, y, W).as_chunks::<32>().0) { *s += block.as_chunks::<4>().0.iter().map(|q| q[0] as u32 + q[1] as u32 + q[2] as u32).sum::<u32>(); }
    }
    sum.map(|s| (s / (BLOCK * ys.len() as u32 * 3)) as u8)
}
impl Watch {
    pub fn new() -> Watch { Watch { known: vec![255; N] } }
    /// The pixels a range of block rows covers.
    pub fn area(rows: &Range<usize>) -> Rect { let y = rows.start as u32 * BLOCK; Rect { x: 0, y, w: W, h: (rows.end as u32 * BLOCK).min(H) - y } }
    /// Stands for the content of a box, as last looked at.
    pub fn sum(&self, r: Rect) -> u64 { Cells::of(r, BLOCK).iter().fold(0xcbf29ce484222325, |h, (x, y)| (h ^ self.known[y * BLOCKS_X + x] as u64).wrapping_mul(0x100000001b3)) }
    /// Compares some block rows with what is known, which takes them over. Adds what changed to `out`, returns the box round
    /// it, one block wider on each side.
    pub fn compare(&mut self, p: &Picture, rows: Range<usize>, out: &mut Changed) -> Option<Rect> {
        let mut round: Option<Cells> = None;
        for by in rows {
            for (bx, now) in means(p, by).into_iter().enumerate() {
                let k = by * BLOCKS_X + bx;
                if now.abs_diff(self.known[k]) > STEP { out.add(bx, by); round = Some(round.map_or(Cells::one(bx, by), |r| r.join(Cells::one(bx, by)))); }
                self.known[k] = now;
            }
        }
        round.map(|r| r.grown(BLOCKS_X, BLOCKS_Y).pixels(BLOCK))
    }
    /// The blocks of one row that are not as known. Takes nothing over.
    pub fn differs(&self, p: &Picture, by: usize) -> impl Iterator<Item = usize> + '_ {
        means(p, by).into_iter().zip(&self.known[by * BLOCKS_X..]).enumerate().filter(|(_, (now, known))| now.abs_diff(**known) > STEP).map(|(bx, _)| bx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_change_is_seen_once_and_only_in_its_rows() {
        let pitch = W as usize * 4;
        let mut px = vec![255u8; pitch * H as usize];
        let mut w = Watch::new();
        for y in 1856..1860 { for x in 2472..2480 { Picture::new(&mut px, pitch).set(x, y, 0); } }   // the short last row
        let p = Picture::new(&mut px, pitch);
        let mut c = Changed::default();
        assert_eq!(w.compare(&p, 0..100, &mut c), None);
        assert_eq!(w.compare(&p, 100..BLOCKS_Y, &mut c), Some(Rect { x: 2464, y: 1848, w: 16, h: 12 }));
        assert!(c.count == 1 && c.has(309, 232));
        assert_eq!(w.compare(&p, 0..BLOCKS_Y, &mut c), None);
    }
    #[test]
    fn a_faint_change_is_noise() {
        let pitch = W as usize * 4;
        let mut px = vec![249u8; pitch * H as usize];
        assert_eq!(Watch::new().compare(&Picture::new(&mut px, pitch), 0..BLOCKS_Y, &mut Changed::default()), None);
        px.fill(248);
        assert_eq!(Watch::new().compare(&Picture::new(&mut px, pitch), 0..BLOCKS_Y, &mut Changed::default()), Some(Rect::ALL));
    }
}

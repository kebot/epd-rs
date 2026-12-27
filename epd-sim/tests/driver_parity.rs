// SPDX-License-Identifier: AGPL-3.0-only
//! What the Rust driver lets through is what the C engine lets through, field by field.
use epd_hal::wire::EbcUpdate;
use epd_sim as _;   // links the engine's C code

extern "C" { fn sim_send_clip(l: *mut u32, t: *mut u32, w: *mut u32, h: *mut u32, wave: *mut u32, mode: *mut u32) -> i32; }

#[test]
fn both_make_an_update_safe_the_same_way() {
    let mut seed = 1u64;
    let mut next = |edges: &[u32]| {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        let r = (seed >> 33) as u32;
        match r % 16 { 0..=2 => edges[(r / 16) as usize % edges.len()], 3 => r.wrapping_mul(2654435761), _ => r / 16 % 2600 }
    };
    let (mut sent, mut refused) = (0, 0);
    for _ in 0..200_000 {
        let edge = [0, 1, 1859, 1860, 1861, 2479, 2480, 2481, u32::MAX];
        let u = EbcUpdate { left: next(&edge), top: next(&edge), width: next(&edge), height: next(&edge), wave: next(&[0, 1, 2, 3, 4, 5, 8]), mode: next(&[0, 1, 2]),
            marker: 7, temp: 0x1000, flags: next(&[0, 0x10000]), dither: 1, quant_bit: 7, alt: [9; 7] };
        let (mut l, mut t, mut w, mut h, mut wave, mut mode) = (u.left, u.top, u.width, u.height, u.wave, u.mode);
        // SAFETY: six numbers of our own.
        let c = unsafe { sim_send_clip(&mut l, &mut t, &mut w, &mut h, &mut wave, &mut mode) } != 0;
        let mut r = u.clone();
        assert_eq!(r.make_safe(), c, "{u:?}");
        if !c { refused += 1; continue; }
        sent += 1;
        assert_eq!(r, EbcUpdate { left: l, top: t, width: w, height: h, wave, mode, marker: 7, temp: 0x1000, ..Default::default() }, "{u:?}");
    }
    assert!(sent > 50_000 && refused > 20_000, "one-sided: {sent} sent, {refused} refused");
}

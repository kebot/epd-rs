// SPDX-License-Identifier: AGPL-3.0-only
//! The driver model against single updates counted on the tablet with the engine stopped (2026-12-26, about 30 C).
use epd_sim::panel::{Panel, Rect, Why, H, W};

const FAST: u8 = 1;
const QUALITY: u8 = 2;

/// On a page of `page`: updates of one box, each with the shade in it at that moment. The frames each one drove.
fn frames(page: u8, sends: &[(u8, u8)]) -> Vec<u32> {
    let mut p = Panel::new(&vec![page; W * H]);
    let at = Rect { x: 1504, y: 640, w: 64, h: 64 };
    sends.iter().enumerate().map(|(k, (wave, shade))| { let t = 1.0 + k as f64; p.update(t, t + 0.012, at, *wave, false, Why::Test, false, |_, _| *shade).frames }).collect()
}

#[test]
fn a_step_inside_a_level_is_no_change() {
    for (from, to, n) in [(0, 8, 0), (0, 16, 29), (0, 30, 29), (0, 32, 29), (0, 48, 29), (255, 248, 0), (255, 240, 0), (255, 236, 29), (255, 232, 29)] {
        assert_eq!(frames(from, &[(QUALITY, to)]), [n], "clean-up from {from} to {to}");
    }
}

#[test]
fn a_grey_sent_fast_counts_as_drawn() {
    for grey in [30, 64, 128, 236] { assert_eq!(frames(255, &[(FAST, grey), (QUALITY, grey)]), [13, 0], "shade {grey}"); }
}

#[test]
fn a_grey_sent_as_black_or_white_is_still_owed() {
    for grey in [30, 64, 128] { assert_eq!(frames(255, &[(FAST, 0), (QUALITY, grey)]), [13, 29], "shade {grey}"); }
    assert_eq!(frames(255, &[(FAST, 255), (QUALITY, 236)]), [0, 29], "a light grey goes out as white");
}

#[test]
fn the_ways_out_of_a_lost_grey() {
    assert_eq!(frames(255, &[(FAST, 30), (FAST, 0), (QUALITY, 30)]), [13, 13, 29], "over black");
    assert_eq!(frames(255, &[(FAST, 30), (QUALITY, 48)]), [13, 29], "one shade off");
    assert_eq!(frames(255, &[(FAST, 30), (FAST, 255), (QUALITY, 30)]), [13, 13, 29], "over white, as the engine does it");
}

/// Measured and not understood: see the rule "same-twice". If the model learns it, turn these round.
#[test]
fn known_gap_the_same_copy_sent_twice() {
    let tablet = [13, 0, 0];
    let model = frames(255, &[(FAST, 0), (FAST, 0), (QUALITY, 30)]);
    assert_eq!(model, [13, 0, 29]);
    assert_ne!(model, tablet, "the model explains it now: move this to the tests above and drop the open rule");
}

#[test]
fn a_fast_update_ends_180_ms_after_its_call() {
    let mut p = Panel::new(&vec![255; W * H]);
    let (a, b) = (Rect { x: 704, y: 640, w: 32, h: 64 }, 0.060);
    p.update(1.0, 1.012, a, FAST, false, Why::Test, false, |_, _| 0);
    let u = p.update(1.0 + b, 1.072, a, FAST, false, Why::Test, false, |x, _| if x < 720 { 0 } else { 255 });
    let ms = (u.done - u.call) * 1000.0;
    assert!((171.0..=204.0).contains(&ms), "{ms}");
}

/// A place sent again while it is still being driven keeps what the first update draws: they overlap, none is cut off.
#[test]
fn a_second_update_does_not_stop_the_first() {
    let mut p = Panel::new(&vec![255; W * H]);
    let at = Rect { x: 704, y: 640, w: 32, h: 32 };
    for (t, shade) in [(1.00, 0), (1.06, 30), (1.12, 0)] { p.update(t, t + 0.012, at, FAST, false, Why::Test, false, |_, _| shade); }
    p.settle_to(1.19);
    assert_eq!(p.glass[640 * W + 704], 0, "the first update's black is there after 180 ms, whatever came since");
}

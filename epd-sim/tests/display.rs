// SPDX-License-Identifier: AGPL-3.0-only
//! The tablet's interface on the simulated panel: what `epdhw square` does there, done here.
use epd_boox::{measure::{measure, square}, Display, Error};
use epd_engine::{Mode, Rect, Request, Wave};
use epd_sim::display::SimDisplay;

const BOX: Rect = Rect { x: 1000, y: 800, w: 64, h: 64 };

#[test]
fn a_black_square_is_drawn_and_taken_back() {
    let mut d = SimDisplay::new(255);
    let [shown, back] = square(&mut d, Request::fast(BOX), 0).unwrap();
    assert_eq!((shown.frames, back.frames), (13, 29));
    assert!((170.0..200.0).contains(&shown.last_frame_ms.unwrap()), "{shown:?}");
    assert!((90.0..130.0).contains(&back.first_frame_ms.unwrap()), "{back:?}");
    assert!(d.panel.glass.iter().all(|p| *p == 15));
    d.picture(&mut |p| assert_eq!(p.luma(1010, 810), 255)).unwrap();
}

#[test]
fn what_did_not_change_is_not_driven_unless_asked_in_full() {
    let mut d = SimDisplay::new(255);
    let same = measure(&mut d, Request::quality(BOX)).unwrap();
    assert_eq!((same.frames, same.first_frame_ms), (0, None));
    assert_eq!(measure(&mut d, Request { at: BOX, wave: Wave::Quality, mode: Mode::Full }).unwrap().frames, 29);
}

#[test]
fn updates_at_the_same_time_share_their_frames() {
    let mut d = SimDisplay::new(255);
    d.picture(&mut |p| for x in 0..200 { p.set(x, 5, 0) }).unwrap();
    d.update(Request::fast(Rect { x: 0, y: 0, w: 100, h: 10 })).unwrap();
    d.update(Request::fast(Rect { x: 100, y: 0, w: 100, h: 10 })).unwrap();
    d.wait(1.0);
    let s = d.status().unwrap();
    assert!((13..=15).contains(&s.frames) && s.idle, "{s:?}");
}

#[test]
fn a_box_outside_is_refused() {
    let mut d = SimDisplay::new(255);
    assert!(matches!(d.update(Request::fast(Rect { x: 2480, ..BOX })), Err(Error::OutsidePanel(_))));
    assert!(d.panel.updates.is_empty());
}

// SPDX-License-Identifier: AGPL-3.0-only
//! Our own Notes, where the engine draws the ink itself: stroke mask, nib, the short tail ahead of the pen.
use epd_sim::{at, panel::{H, W}, report::glass, scene::to_page, App, Scene, Stroke};

fn zigzag() -> Stroke { Stroke::through(&[at(300, 500), at(1500, 700), at(300, 900), at(1500, 1100)]).over_ms(1200) }

#[test]
fn a_page_of_strokes_ends_as_the_app_drew_it() {
    let mut s = Scene::new(App::notes()).named("notes page");
    for k in 0..6 { s = s.pen(Stroke::scribble(at(250, 400 + 200 * k), at(1600, 400 + 200 * k))).wait_ms(150); }
    s.run().expect().complete().no_flash().all_pen_sent().pen_median_under_ms(13.0).pen_p90_under_ms(26.0);
}

/// The line stands on the glass before the app has drawn anything: the engine's ink alone must be whole and as wide as the nib.
#[test]
fn the_engines_own_line_is_whole() {
    let app = App { delay_ms: 2000.0, ..App::notes() };
    let s = Scene::new(app).pen(zigzag());
    let path: Vec<(i32, i32)> = s.run().pen.iter().map(|p| (p.x, p.y)).collect();
    let (mut seen, mut points) = (0, 0);
    s.run_seen(&[1650.0], &mut |w| {   // 400 ms after the lift, before the app's picture
        let dark = |x: i32, y: i32| w.panel.glass[y as usize * W + x as usize] < 4;
        for p in path.windows(2) {
            let ((ax, ay), (bx, by)) = (p[0], p[1]);
            for i in 0..8 {
                let (x, y) = (ax + (bx - ax) * i / 8, ay + (by - ay) * i / 8);
                assert!((-1..=1).any(|d| dark(x + d, y)), "a gap in the engine's line at {:?}", to_page(x as usize, y as usize));
                seen += (-6..=6).filter(|d| dark(x + d, y)).count();
                points += 1;
            }
        }
    }).unwrap();
    let width = seen as f64 / points as f64;
    assert!((2.0..=7.0).contains(&width), "the line is {width:.1} pixels wide");
}

/// The tail leads the pen by at most predict_px (18) and leaves nothing behind where the pen turned.
#[test]
fn the_tail_ahead_of_the_pen_stays_short_and_goes() {
    let run = Scene::new(App { delay_ms: 2000.0, ..App::notes() }).pen(zigzag()).run();
    assert!(run.counter("predict_draws") > 50, "no tail was drawn: the test tests nothing");
    let path: Vec<(i32, i32)> = run.pen.iter().map(|p| (p.x, p.y)).collect();
    let far = |x: usize, y: usize| path.iter().all(|p| (p.0 - x as i32).pow(2) + (p.1 - y as i32).pow(2) > 14 * 14);
    let stop = [900.0, 1100.0, 1650.0];
    Scene::new(App { delay_ms: 2000.0, ..App::notes() }).pen(zigzag()).run_seen(&stop, &mut |w| {
        for y in 0..H { for x in 0..W { if w.panel.glass[y * W + x] < 4 && far(x, y) { panic!("ink away from the pen's path at {:?}", to_page(x, y)); } } }
    }).unwrap();
}

/// How far the ink handed to the panel runs ahead of the pen, at speeds from slow to quick.
#[test]
fn the_tail_is_never_longer_than_its_limit() {
    for ms in [1500, 700, 300] {
        let s = Scene::new(App { delay_ms: 3000.0, ..App::notes() }).pen(Stroke::line(at(930, 300), at(930, 2100)).over_ms(ms));
        let pen = s.run().pen;
        let stops: Vec<f64> = (1..10).map(|k| 50.0 + ms as f64 * k as f64 / 10.0).collect();
        s.run_seen(&stops, &mut |w| {
            let at_pen = pen.iter().rev().find(|p| p.t <= w.now).unwrap().x;   // down the page is panel X
            let tip = (0..W).rev().find(|x| (900..960).any(|y| w.panel.believed[(H - 1 - y) * W + x] < 4)).unwrap() as i32;
            assert!(tip - at_pen <= 18 + 4, "{} pixels ahead of the pen ({ms} ms stroke)", tip - at_pen);
        }).unwrap();
    }
}

/// The app draws a stroke while the next is being written: the engine's ink must survive the new picture.
#[test]
fn ink_survives_the_apps_pictures() {
    let mut s = Scene::new(App { delay_ms: 120.0, ..App::notes() });
    for k in 0..8 { s = s.pen(Stroke::line(at(300, 500 + 60 * k), at(1500, 520 + 60 * k)).over_ms(160)); }
    let mut worst = 0;
    s.run_seen(&[1600.0, 1800.0, 2000.0, 2200.0], &mut |w| worst = worst.max(glass(w).missing * 100 / glass(w).ink.max(1))).unwrap();
    assert!(worst <= 25, "{worst} % of the app's ink is not on the glass");
}

#[test]
fn a_dot_and_the_edges() {
    Scene::new(App::notes()).pen(Stroke::dot(at(930, 1240))).run().expect().complete();
    Scene::new(App::notes()).pen(Stroke::through(&[at(0, 0), at(1859, 0), at(1859, 2479), at(0, 2479), at(0, 0)]).over_ms(1500)).run().expect().complete();
}

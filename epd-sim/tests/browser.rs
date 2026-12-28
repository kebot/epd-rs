// SPDX-License-Identifier: AGPL-3.0-only
//! Excalidraw in the browser: its ink comes long after the pen, in bursts, the end of a stroke after the lift.
use epd_sim::{at, engine::{Kind, Signal}, panel::Why, recording::Recording, report::glass, scene::Tool, App, Run, Scene, Stroke};

/// Of the ink: the part that waits more than 50 ms once the app shows it, and the longest wait in ms.
fn late(waits: Vec<Option<f64>>) -> (f64, f64) {
    let w: Vec<f64> = waits.into_iter().map(|w| w.expect("ink that was never sent") * 1000.0).collect();
    (w.iter().filter(|w| **w > 50.0).count() as f64 / w.len() as f64, w.iter().copied().fold(0.0, f64::max))
}
fn replay(kind: Kind, name: &str) -> (Run, (f64, f64)) {
    let file = format!("{}/recordings/excalidraw-{name}.txt", env!("CARGO_MANIFEST_DIR"));
    let rec = Recording::parse(&std::fs::read_to_string(file).unwrap()).unwrap();
    let run = rec.scene().engine(kind).run();
    let l = late(rec.waits(&run));
    (run, l)
}
/// Recording, and the part of its ink that waited more than 50 ms on the tablet. Both engines then followed only the last 0.13 s
/// of the pen's trail; the C engine still does.
const TABLET: [(&str, f64); 4] = [("c1", 0.32), ("c2", 0.34), ("rust1", 0.49), ("rust2", 0.52)];

#[test]
fn ink_is_as_late_here_as_on_the_tablet() {
    for (name, there) in TABLET { let here = replay(Kind::C, name).1 .0; assert!((here - there).abs() <= 0.08, "{name}: {here:.2} here, {there} there"); }
}
#[test]
fn late_ink_goes_when_the_app_shows_it() {
    let all = TABLET.map(|(name, _)| { let (r, l) = replay(Kind::Rust, name); println!("{name}: {:.2} late, longest {:.0} ms, {} updates", l.0, l.1, r.updates().len()); assert!(r.updates().iter().all(|u| !u.full)); l });
    assert!(all.iter().all(|l| l.0 <= 0.05 && l.1 <= 150.0), "{all:.2?}");
}
/// Handwriting, long lines, dots, over ink that is there already.
#[test]
fn strokes_of_all_kinds() {
    let write = |lag: App| {
        let mut s = Scene::new(lag).engine(Kind::Rust).page(at(200, 700), at(1700, 706), 0);
        for i in 0..4 { s = s.pen(Stroke::scribble(at(300, 600 + i * 200), at(900 + i * 200, 620 + i * 200))).pen(Stroke::line(at(1500, 500 + i * 200), at(1400, 640 + i * 200)).over_ms(180)).wait_ms(120).pen(Stroke::dot(at(1600, 500 + i * 200))); }
        s.pen(Stroke::line(at(200, 2000), at(1700, 2300)).over_ms(700))
    };
    let slower = App { delay_ms: 200.0, swing_ms: 200.0, ..App::excalidraw() };
    for (name, app) in [("as measured", App::excalidraw()), ("slower", slower), ("quick", App::dark_grey())] {
        let r = write(app).named(name).run();
        let l = late(r.waits());
        println!("{name}: {:.2} late, longest {:.0} ms, {} updates for {} pictures", l.0, l.1, r.updates().len(), r.world.shown.len());
        r.expect().complete().no_flash();
        assert!(l.0 <= 0.05 && l.1 <= 150.0, "{name}: {l:.2?}");
    }
}
/// An update taken is not ink on the glass: with pictures this close the driver often copies a later one than was made ready.
#[test]
fn late_ink_is_on_the_glass_long_before_the_redraw() {
    for app in [App::excalidraw(), App { picture_ms: 13.0, ..App::excalidraw() }] {
        for s in [Stroke::scribble(at(300, 900), at(1500, 900)), Stroke::line(at(200, 400), at(900, 1400)), Stroke::line(at(1600, 2000), at(400, 1700)), Stroke::scribble(at(1600, 2000), at(400, 1700))] {
            let g = Scene::new(app.clone()).engine(Kind::Rust).pen(s).glass_after_lift(700.0);
            assert!(g.missing * 100 <= g.ink, "{} of {} pixels do not show", g.missing, g.ink);
        }
    }
}
/// The first quality update after the last picture: ms from that picture.
fn drawn_after(r: &Run) -> f64 {
    let shown = *r.world.shown.last().unwrap();
    r.updates().iter().find(|u| u.why == Why::Settle && u.call >= shown).map_or(f64::MAX, |u| (u.call - shown) * 1000.0)
}
fn no_ink() -> Scene { Scene::new(App { delay_ms: 9000.0, ..App::plain() }).engine(Kind::Rust) }
fn longest(r: &Run) -> f64 { late(r.waits()).1 }

/// The pen taps something, which leaves no ink: the page it opens is drawn whole and as soon as after a finger's tap.
#[test]
fn a_page_opened_by_the_pen_does_not_wait() {
    for wait in [20, 100, 450, 800] {
        let r = no_ink().pen(Stroke::dot(at(900, 900))).wait_ms(wait).app_paints(at(0, 0), at(1859, 2479), 100).run();
        let (u, ms) = (&r.updates()[0], (r.updates()[0].call - r.world.shown[0]) * 1000.0);
        assert!(u.why == Why::Settle && ms < 100.0, "{:?} after {ms:.0} ms", u.why);
    }
}
/// The button lights up under the pen, then its menu opens, over the button or beside it.
#[test]
fn a_menu_opened_by_the_pen_does_not_wait() {
    for y in [300, 1300] {
        let r = no_ink().pen(Stroke::dot(at(900, 900))).app_paints(at(850, 850), at(950, 950), 200).wait_ms(150).app_paints(at(300, y), at(1100, y + 800), 230).run();
        assert!(drawn_after(&r) < 100.0, "{:.0} ms", drawn_after(&r));
        r.expect().complete();
    }
}
/// Dense ink that comes all at once, long after the lift, is no page.
#[test]
fn a_dense_scribble_after_the_lift_goes_at_once() {
    let hatch: Vec<_> = (0..=30).map(|i| at(if i % 2 == 0 { 500 } else { 1100 }, 800 + i * 20)).collect();
    let app = App { delay_ms: 650.0, swing_ms: 0.0, tail_ms: 0.0, ..App::excalidraw() };
    let r = Scene::new(app).engine(Kind::Rust).pen(Stroke::through(&hatch).over_ms(600)).run();
    assert!(longest(&r) <= 80.0, "{:.0} ms", longest(&r));   // a picture that comes up during the send, and once more
    r.expect().complete().no_flash();
}
/// Ink all over the page at a stroke's pace looks to the watch like a page that moves.
#[test]
fn a_stroke_across_the_whole_page_is_no_scroll() {
    let zigzag: Vec<_> = (0..=20).map(|i| at(if i % 2 == 0 { 50 } else { 1800 }, 100 + i * 110)).collect();
    let r = Scene::new(App::excalidraw()).engine(Kind::Rust).pen(Stroke::through(&zigzag).over_ms(1200)).run();
    assert!(r.counter("pen_eager_scrolls") == 0 && longest(&r) <= 150.0, "{:.0} ms", longest(&r));
}
/// A toolbar changes between the lift and the ink: drawing it does not end the wait for the ink.
#[test]
fn ink_after_another_change_is_not_late() {
    let app = App { delay_ms: 250.0, swing_ms: 0.0, tail_ms: 0.0, ..App::excalidraw() };
    for wait in [0, 20, 60, 120] {
        let r = Scene::new(app.clone()).engine(Kind::Rust).pen(Stroke::dot(at(900, 900))).wait_ms(wait).app_paints(at(100, 2300), at(200, 2400), 100).run();
        assert!(longest(&r) <= 110.0, "toolbar after {wait} ms: ink after {:.0} ms", longest(&r));
        r.expect().complete();
    }
}
/// The last picture of a shape comes after the lift, and no other after it: its edges far from the pen go all the same.
#[test]
fn a_late_shape_is_whole_long_before_the_redraw() {
    for s in [Stroke::line(at(300, 500), at(1400, 1900)), Stroke::line(at(300, 500), at(1400, 1900)).over_ms(150)] {
        let g = Scene::new(App::excalidraw().tool(Tool::Rectangle)).engine(Kind::Rust).pen(s).glass_after_lift(700.0);
        assert!((g.missing + g.leftover) * 20 <= g.ink, "{} missing, {} left over of {}", g.missing, g.leftover, g.ink);
    }
}
/// A finger moves the canvas right after a stroke: it is followed as ever, however little is on the page.
#[test]
fn a_finger_moves_the_page_after_a_stroke() {
    let full = |mut s: Scene| { for i in 0..30 { s = s.page(at(100, 100 + i * 80), at(400 + i * 37 % 1300, 140 + i * 80), 0); } s };
    let sparse = |s: Scene| s.page(at(300, 900), at(900, 906), 0).page(at(1200, 1700), at(1600, 1706), 0);
    for page in [full(Scene::new(App::excalidraw())), sparse(Scene::new(App::excalidraw()))] {
        let r = page.engine(Kind::Rust).pen(Stroke::line(at(300, 500), at(1400, 1500))).wait_ms(300).swipe(at(900, 1900), at(900, 900), 600, 600).run();
        let live: Vec<f64> = r.updates().iter().filter(|u| u.why == Why::Live).map(|u| u.call).collect();
        let first = r.world.shown.iter().find(|t| **t > r.pen.last().unwrap().t + 0.3).unwrap();
        assert!(live.len() >= 6 && live[0] - first < 0.15, "{} live updates", live.len());
        r.expect().complete();
    }
}
/// The greys of a stroke are drawn: what changes under it then is no ink, and comes in greys at once.
#[test]
fn a_change_under_a_finished_stroke_is_no_ink() {
    let r = Scene::new(App::dark_grey()).engine(Kind::Rust).pen(Stroke::line(at(300, 500), at(800, 900))).wait_ms(750).app_paints(at(760, 860), at(840, 940), 200).run();
    let shown = *r.world.shown.last().unwrap();
    assert_eq!(r.updates().iter().find(|u| u.call >= shown).map(|u| u.why), Some(Why::Settle));
    r.expect().complete();
}
/// Something on the page never rests. The stroke's ink is waited for, but not for ever.
#[test]
fn an_animation_after_a_stroke_does_not_starve_the_screen() {
    let mut s = Scene::new(App::excalidraw()).engine(Kind::Rust).pen(Stroke::scribble(at(300, 900), at(1500, 900)));
    for i in 0..250 { s = s.app_paints(at(700, 1850), at(800, 1950), if i % 2 == 0 { 0 } else { 255 }).wait_ms(16); }
    let r = s.run();
    let lift = r.pen.last().unwrap().t;
    let first = r.updates().iter().find(|u| u.why == Why::Settle).unwrap().call - lift;
    assert!(first < 2.0, "nothing but ink for {first:.1} s");
}
#[test]
fn a_page_after_a_clean_does_not_wait() {
    let r = Scene::new(App::dark_grey()).engine(Kind::Rust).pen(Stroke::line(at(300, 500), at(1400, 1500))).signal(Signal::CleanAsked).wait_ms(2500).app_paints(at(0, 0), at(1859, 2479), 100).run();
    assert!(drawn_after(&r) < 100.0, "{:.0} ms", drawn_after(&r));
}
/// Another app right after a stroke, at every moment of what is still to be done for the stroke.
#[test]
fn another_app_after_a_stroke_is_drawn_at_once_and_whole() {
    for wait in [0, 20, 60, 200] {
        let r = Scene::new(App::dark_grey()).engine(Kind::Rust).pen(Stroke::line(at(300, 500), at(800, 900)).over_ms(150)).wait_ms(wait).app_paints(at(100, 300), at(1500, 1500), 100).signal(Signal::App("other")).run();
        assert!(drawn_after(&r) < 250.0, "{:.0} ms", drawn_after(&r));
        r.expect().complete();
    }
    for wait in (1400..1900).step_by(50) {   // the strokes are white on the glass, and the new app leaves them on the screen
        Scene::new(App::dark_grey()).engine(Kind::Rust).pen(Stroke::line(at(300, 500), at(800, 900))).wait_ms(wait).signal(Signal::App("other")).run().expect().complete();
    }
}
/// These found faults: ink whose greys were lost because it came just as the wait for it ended, or because a new page ran into it.
const ONCE_WRONG: [u64; 8] = [417, 744, 921, 1123, 1416, 1657, 1968, 2165];
/// Late ink of every kind among pages, fingers and other apps: the glass must end as the screen, without a full flash.
#[test]
fn whatever_comes_late_the_screen_ends_complete() {
    // SEED=38: just that one; STORIES=2000: more of them
    let all: Vec<u64> = std::env::var("SEED").map_or((0..std::env::var("STORIES").map_or(100, |n| n.parse().unwrap())).chain(ONCE_WRONG).collect(), |s| vec![s.parse().unwrap()]);
    let bad: Vec<String> = std::thread::scope(|sc| { let h: Vec<_> = (0..8).map(|k| { let all = &all; sc.spawn(move || all.iter().skip(k).step_by(8).filter_map(|seed| chance(*seed)).collect::<Vec<_>>()) }).collect(); h.into_iter().flat_map(|h| h.join().unwrap()).collect() });
    assert!(bad.is_empty(), "{} wrong\n{}", bad.len(), bad[..bad.len().min(12)].join("\n"));
}
fn chance(seed: u64) -> Option<String> {
    let mut x = seed * 104729 + 7;
    let mut dice = |n: usize| { x = x.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407); ((x >> 33) % n as u64) as i32 };
    macro_rules! one_of { ($($v:expr),*) => { { let all = [$($v),*]; all[dice(all.len()) as usize] } } }
    let app = App { delay_ms: one_of!(34.0, 110.0, 300.0, 700.0, 960.0, 985.0, 995.0, 1005.0), swing_ms: one_of!(0.0, 20.0, 160.0), picture_ms: one_of!(13.0, 16.7, 27.0), tail_ms: one_of!(0.0, 320.0), width: one_of!(2, 4, 12, 40, 90),
        shade: one_of!(0, 30, 100, 140, 150, 200, 236), tool: one_of!(Tool::Ink, Tool::Ink, Tool::Rectangle, Tool::Scroll), drawing_ms: one_of!(0.0, 3.5, 9.0, 15.0), notes: false };
    let mut s = Scene::new(app).engine(Kind::Rust).named(&format!("late {seed}")).copy_at(one_of!(0.0, 0.5, 1.0));
    for i in 0..dice(20) { s = s.page(at(100, 100 + i * 80), at(400 + i * 37 % 1300, 140 + i * 80), one_of!(0, 128, 60)); }
    for _ in 0..2 + dice(6) {
        let (a, b) = (at(dice(1800), dice(2400)), at(dice(1800), dice(2400)));
        s = match dice(12) {
            0..=2 => s.pen(Stroke::line(a, b).over_ms(80 + dice(900) as u32)),
            3 => s.pen(Stroke::scribble(a, b)),
            4 => s.pen(Stroke::dot(a)),
            5 => s.swipe(at(900, 1900), at(900, 1900 - dice(1500)), 100 + dice(900) as u32, 300 + dice(900) as u32),
            6 => s.tap(a),
            7 => { let k = dice(9); s = s.app_paints(at(0, 0), at(1859, 2479), 255); for i in 0..30 { s = s.app_paints(at(100, 100 + i * 80), at(400 + (i + k) * 37 % 1300, 140 + i * 80), if i % 5 == 0 { 128 } else { 0 }); } s }
            8 => s.signal(Signal::App(one_of!("other", "sim.app"))),
            9 => s.app_paints(a, b, dice(255) as u8),
            10 => s.engine_held_ms(dice(300) as u32),
            _ => s.signal(Signal::QuickPanel).wait_ms(40).app_paints(at(100, 0), at(1700, 1200), 230),
        }.wait_ms(one_of!(0, 5, 60, 300, 900, 2500));
    }
    let r = s.run();
    let (g, flash) = (glass(&r.world), r.updates().iter().any(|u| u.full));
    // A step of one level, or a few pixels in a block, is below what the watch tells from noise.
    (g.missing + g.leftover > 8 || flash).then(|| format!("{seed}: {} missing, {} left over {:?}{}", g.missing, g.leftover, g.places.first(), if flash { " FLASH" } else { "" }))
}

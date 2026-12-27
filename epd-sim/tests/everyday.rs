// SPDX-License-Identifier: AGPL-3.0-only
//! Everything but the pen: opening apps, scrolling, typing, tapping, the Quick Panel, sleeping. What to expect was recorded
//! on the tablet with the C engine (2026-12-27); there is no C side to run here, its code for this is not cut out.
use epd_engine::ask::Ask;
use epd_sim::{at, engine::{Kind, Signal}, panel::Why, report::glass, scene::{to_panel, At}, App, Run, Scene, Stroke};

fn page() -> Scene { page_in(App::plain()) }
fn page_in(app: App) -> Scene {
    let mut s = Scene::new(app).engine(Kind::Rust);
    for i in 0..30 { s = s.page(at(100, 100 + i * 80), at(400 + i * 37 % 1300, 140 + i * 80), if i % 5 == 0 { 128 } else { 0 }); }
    s
}
fn whole(s: Scene, shade: u8) -> Scene { s.app_paints(at(0, 0), at(1859, 2479), shade) }
fn new_page(s: Scene) -> Scene { whole(s, 255).app_paints(at(200, 200), at(1500, 900), 100) }
fn whys(r: &Run) -> Vec<Why> { r.updates().iter().map(|u| u.why).collect() }
fn complete(r: &Run) { let g = glass(&r.world); assert!(g.missing + g.leftover + g.off_shade == 0, "{}: {g:?}\n{:?}", r.name, whys(r)); }
/// Milliseconds from the start of the story.
fn times(r: &Run) -> Vec<f64> { r.updates().iter().map(|u| Run::ms(u.call)).collect() }
fn boxed(a: At, b: At) -> epd_hal::Rect { let (p, q) = (to_panel(a), to_panel(b)); epd_hal::Rect { x: p.0.min(q.0) as u32, y: p.1.min(q.1) as u32, w: p.0.abs_diff(q.0) + 1, h: p.1.abs_diff(q.1) + 1 } }

#[test]
fn an_app_opens_in_one_quality_update() {
    let r = new_page(page().wait_ms(100)).run();
    assert_eq!(whys(&r), [Why::Settle]);
    assert!(times(&r)[0] < 200.0 && r.updates()[0].wave == 2 && !r.updates()[0].full);
    complete(&r);
}
#[test]
fn a_scroll_follows_the_finger_and_ends_complete() {
    let r = page().swipe(at(900, 1900), at(900, 900), 600, 700).wait_ms(1500).run();
    let w = whys(&r);
    let live = w.iter().filter(|w| **w == Why::Live).count();
    assert!((6..=12).contains(&live), "{w:?}");
    assert!(times(&r)[0] < 160.0, "the first one after {:.0} ms", times(&r)[0]);
    assert_eq!(w.last(), Some(&Why::Settle));
    assert!(r.updates().iter().all(|u| !u.full) && w.len() <= live + 2, "{w:?}");
    complete(&r);
}
#[test]
fn a_change_under_a_resting_finger_is_drawn() {
    let r = page().tap(at(900, 900)).app_paints(at(800, 800), at(1000, 1000), 0).wait_ms(50).run();
    assert_eq!(whys(&r), [Why::Settle]);
    complete(&r);
}
/// Three pictures while the engine looks and sends, then rest: the same buffer is on the screen again, and nothing else tells of them.
#[test]
fn three_pictures_during_one_turn_are_not_missed() {
    for rest in (16..100).step_by(3) {
        let mut s = page().named(&format!("rest {rest}")).app_paints(at(200, 300), at(1600, 900), 100).wait_ms(rest);
        for i in 0..3 { s = s.app_paints(at(200, 1000 + i * 400), at(1600, 1300 + i * 400), 0).wait_ms(14); }
        let r = s.run();
        complete(&r);
        let ms = (r.updates().last().unwrap().call - r.world.shown.last().unwrap()) * 1000.0;
        assert!(ms < 700.0, "{}: drawn {ms:.0} ms after the last picture", r.name);
    }
}
#[test]
fn an_endless_animation_does_not_starve_the_screen() {
    let mut s = page();
    for i in 0..120 { s = s.app_paints(at(100 + i * 10, 1000), at(200 + i * 10, 1100), 0).wait_ms(16); }
    let r = s.run();
    let t = times(&r);
    assert!(t[0] < 500.0 && t.len() >= 3 && t.windows(2).all(|w| w[1] - w[0] < 1100.0), "{t:.0?}");
    complete(&r);
}
#[test]
fn a_tapped_row_does_not_hold_up_its_page() {
    let row = |s: Scene| s.tap(at(900, 1000)).app_paints(at(30, 930), at(1800, 1070), 200).wait_ms(180);
    let r = new_page(row(page())).run();
    assert_eq!(whys(&r), [Why::Settle], "the row's shade went out first: the page waited for the panel");
    complete(&r);
    let r = row(page()).run();   // no page came
    assert!(whys(&r) == [Why::Settle] && times(&r)[0] < 500.0);
    complete(&r);
}
/// A pen's tap leaves nothing to wait for: the page is not held up as ink would be.
#[test]
fn a_page_long_after_a_pens_tap_is_drawn_at_once() {
    let r = new_page(page().pen(Stroke::dot(at(900, 900))).wait_ms(900)).run();
    let u = r.updates().iter().find(|u| u.why == Why::Settle && u.at.w > 1200).unwrap();
    assert!(u.call - r.world.shown.last().unwrap() < 0.3, "{:.0} ms after the page", (u.call - r.world.shown.last().unwrap()) * 1000.0);
    complete(&r);
}
#[test]
fn a_blinking_cursor_rests() {
    let mut s = page();
    for i in 0..20 { s = s.app_paints(at(500, 2440), at(504, 2470), if i % 2 == 0 { 0 } else { 255 }).wait_ms(500); }
    assert!(s.run().updates().len() <= 4);
}
#[test]
fn a_key_shows_at_once_and_its_greys_after_the_typing() {
    let r = page().signal(Signal::Typing(true)).app_paints(at(300, 300), at(330, 340), 100).wait_ms(1500).signal(Signal::Typing(false)).run();
    assert_eq!(whys(&r)[..2], [Why::Live, Why::Settle]);
    let u = r.updates();
    assert!(u[1].call - u[0].call > 1.4, "the greys waited");
    complete(&r);
}
#[test]
fn typing_shows_while_keys_come() {
    let mut s = page().signal(Signal::Typing(true));
    for i in 0..60 { s = s.app_paints(at(100 + i * 12, 60), at(108 + i * 12, 90), 0).wait_ms(16); }
    let r = s.signal(Signal::Typing(false)).run();
    let t = times(&r);
    assert!(t[0] < 400.0 && whys(&r).iter().filter(|w| **w == Why::Live).count() >= 2, "{t:.0?} {:?}", whys(&r));
    complete(&r);
}
#[test]
fn the_quick_panel_is_up_at_once() {
    let r = page().signal(Signal::QuickPanel).wait_ms(60).app_paints(at(100, 0), at(1700, 1200), 230).app_paints(at(200, 100), at(900, 300), 0).run();
    assert_eq!(whys(&r), [Why::Live, Why::Settle]);
    assert!(times(&r)[0] < 200.0 && r.updates()[1].at.w == 2480);
    complete(&r);
}
#[test]
fn a_clean_drives_everything() {
    let r = page().signal(Signal::CleanAsked).run();
    assert!(whys(&r) == [Why::Clean] && r.updates()[0].full);
    complete(&r);
}
#[test]
fn an_app_in_speed_stays_black_and_white() {
    let r = page().signal(Signal::Speed(true)).wait_ms(10).app_paints(at(300, 300), at(900, 900), 100).run();
    assert!(r.updates().iter().all(|u| u.wave == 1));
}
#[test]
fn sleep_shows_its_picture_and_a_wake_the_page() {
    let mut s = whole(page().signal(Signal::Display(false)).wait_ms(50), 0).wait_ms(3000);
    let mut asleep = None;
    s = s.signal(Signal::Display(true)).wait_ms(30);
    s = new_page(whole(s, 0).wait_ms(250));
    let r = s.run_seen(&[2500.0], &mut |w| asleep = Some(w.panel.glass.clone())).unwrap();
    assert_eq!(whys(&r)[..2], [Why::Sleep, Why::Clean], "{:?}", whys(&r));
    let glass = asleep.unwrap();
    let ink = glass.iter().filter(|p| **p < 4).count();
    assert!((ink as f64 / glass.len() as f64 - 0.5).abs() < 0.05, "the stripes are not on the glass");
    assert!((3300.0..3600.0).contains(&times(&r)[1]), "{:?}", times(&r));
    complete(&r);
}
#[test]
fn an_apps_page_goes_once_and_when_it_asks() {
    let ask = Ask { at: epd_hal::Rect::ALL, full: false, picture: None, ready: false, gentle: false };
    let r = new_page(page().signal(Signal::Ask(ask)).wait_ms(60)).run();
    assert_eq!(whys(&r), [Why::Asked]);
    complete(&r);
}
#[test]
fn an_apps_picture_does_not_wait_for_androids() {
    let (a, b) = (at(300, 300), at(499, 499));
    let r = page().signal(Signal::Ask(Ask { at: boxed(a, b), full: false, picture: Some(vec![0; 40000]), ready: false, gentle: false })).wait_ms(120).app_paints(a, b, 0).run();
    assert!(whys(&r)[0] == Why::Asked && times(&r)[0] < 40.0);
    complete(&r);
}
#[test]
fn rubbed_out_ink_leaves_no_trace_where_the_app_asks() {
    let s = Scene::new(App::notes()).engine(Kind::Rust).pen(Stroke::line(at(300, 300), at(600, 300))).wait_ms(300);
    let r = s.app_paints(at(280, 280), at(640, 320), 255).signal(Signal::Ask(Ask { at: boxed(at(280, 280), at(640, 320)), full: true, picture: None, ready: true, gentle: false })).run();
    assert!(r.updates().iter().any(|u| u.why == Why::Asked && u.full && u.at.w < 200));
    complete(&r);
}

/// A flash of even a small box flashes the whole panel (the owner, twice).
#[test]
fn a_finished_stroke_never_flashes() {
    let mut s = Scene::new(App::notes()).engine(Kind::Rust);
    for i in 0..3 {
        let (a, b) = (to_panel(at(300, 400 + i * 120)), to_panel(at(900, 380 + i * 120)));
        s = s.pen(Stroke::line(at(300, 400 + i * 120), at(900, 380 + i * 120))).signal(Signal::Dry(epd_hal::Rect { x: b.0 as u32 - 20, y: b.1 as u32 - 20, w: (a.0 - b.0) as u32 + 40, h: (a.1 - b.1) as u32 + 40 })).wait_ms(1500);
    }
    let r = s.run();
    assert!(whys(&r).contains(&Why::Asked) && r.updates().iter().all(|u| !u.full), "{:?}", r.updates().iter().filter(|u| u.full).map(|u| (u.why, u.at)).collect::<Vec<_>>());
    complete(&r);
}
/// These found faults: a later picture copied than was compared, greys lost beside a stroke.
const ONCE_WRONG: [u64; 21] = [279, 281, 283, 388, 486, 526, 580, 749, 821, 832, 909, 1034, 1245, 1318, 1448, 1580, 1649, 1815, 1826, 1842, 1934];
/// Anything in any order: the glass must end as the screen, without a full flash nobody asked for.
#[test]
fn whatever_happens_the_screen_ends_complete() {
    // SEED=38: just that one; STORIES=2000: more of them
    let all: Vec<u64> = std::env::var("SEED").map_or((0..std::env::var("STORIES").map_or(300, |n| n.parse().unwrap())).chain(ONCE_WRONG).collect(), |s| vec![s.parse().unwrap()]);
    let bad: Vec<String> = std::thread::scope(|sc| { let h: Vec<_> = (0..8).map(|k| { let all = &all; sc.spawn(move || all.iter().skip(k).step_by(8).filter_map(|seed| chance(*seed)).collect::<Vec<_>>()) }).collect(); h.into_iter().flat_map(|h| h.join().unwrap()).collect() });
    assert!(bad.is_empty(), "{} wrong\n{}", bad.len(), bad[..bad.len().min(12)].join("\n"));
}
fn chance(seed: u64) -> Option<String> {
        let mut x = seed * 7919 + 3;
        let mut dice = |n: i32| { x = x.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407); ((x >> 33) % n as u64) as i32 };
        let mut s = page_in(if seed % 3 == 1 && !ONCE_WRONG.contains(&seed) { App::excalidraw() } else { App::plain() }).named(&format!("chance {seed}"));
        let (mut cleans, mut asks) = (false, false);
        for _ in 0..3 + dice(6) {
            let (a, b) = (at(dice(1500), dice(2100)), at(200 + dice(1600), 200 + dice(2200)));
            s = match dice(11) {
                0 => s.swipe(at(900, 1900), at(900, 1900 - dice(1500)), 100 + dice(900) as u32, 300 + dice(900) as u32),
                1 => s.tap(a),
                2 => new_page(s),
                3 => s.signal(Signal::QuickPanel).wait_ms(40).app_paints(at(100, 0), at(1700, 1200), 230),
                4 => { cleans = true; s.signal(Signal::CleanAsked) }
                5 => s.signal(Signal::Typing(dice(2) == 0)),
                6 => s.pen(Stroke::line(a, b).over_ms(200 + dice(500) as u32)),
                7 => { asks = true; s.signal(Signal::Ask(Ask { at: boxed(a, b), full: dice(2) == 0, picture: None, ready: false, gentle: false })).wait_ms(dice(100) as u32).app_paints(a, b, dice(255) as u8) }
                8 => { cleans = true; s.signal(Signal::Display(false)).wait_ms(dice(2500) as u32).signal(Signal::Display(true)).wait_ms(30) }
                9 => s.engine_held_ms(dice(300) as u32),
                _ => s.app_paints(a, b, dice(255) as u8),
            }.wait_ms([5, 60, 300, 900, 2500][dice(5) as usize]);
        }
        s = s.signal(Signal::Typing(false));   // two seconds after the last key
        let r = s.run();
        let g = glass(&r.world);
        // every full update flashes the whole panel, however small its box
        let flash = r.updates().iter().any(|u| u.full && !(if u.why == Why::Asked { asks } else { cleans }));
        (g.missing + g.leftover + g.off_shade > 0 || flash).then(|| format!("{seed}: {} missing, {} left over, {} off shade {:?}{} {:?}", g.missing, g.leftover, g.off_shade, g.places.first(), if flash { " FLASH" } else { "" }, whys(&r)))
}

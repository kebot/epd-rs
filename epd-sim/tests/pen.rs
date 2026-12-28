// SPDX-License-Identifier: AGPL-3.0-only
//! The pen in apps that draw their own ink, on the engine's real code. A new test starts as a copy of the first one.
use epd_sim::{at, engine::{Kind, Pen}, panel::Why, scene::{to_panel, Tool}, App, Run, Scene, Stroke};

#[test]
fn a_grey_stroke_is_complete() {
    Scene::new(App::dark_grey())
        .named("grey stroke")
        .pen(Stroke::line(at(300, 500), at(1500, 1900)))
        .run()
        .expect()
        .complete()
        .no_flash()
        .all_pen_sent();
}

/// The test above can fail: without the redraw the C engine loses greys, wherever the app happens to swap its picture.
#[test]
fn without_the_redraw_greys_are_lost() {
    let run = Scene::new(App::dark_grey()).engine(Kind::C).named("no redraw").set("pen_idle_full_ms", 0).pen(Stroke::scribble(at(300, 900), at(1500, 900))).run();
    let g = run.summary().glass;
    assert!(g.missing + g.off_shade > 100, "{g:?}");
}

/// The Rust engine sends such a place again at once, so that nothing is missing until the redraw either.
#[test]
fn rust_needs_no_redraw_to_be_complete() {
    for tool in [Tool::Ink, Tool::Rectangle] {
        let run = Scene::new(App { drawing_ms: 15.0, ..App::dark_grey().tool(tool) }).engine(Kind::Rust).set("pen_idle_full_ms", 0).pen(Stroke::scribble(at(300, 900), at(1500, 1300))).run();
        assert!(run.updates().iter().any(|u| u.swapped), "no picture was swapped: the test tests nothing");
        run.expect().complete();
    }
}

/// Not only in the end: the ink is there while someone writes, long before the redraw.
#[test]
fn ink_shows_at_once() {
    for (app, name) in [(App::plain(), "black"), (App::dark_grey(), "dark grey"), (App::plain().shade(100), "grey")] {
        let g = Scene::new(app).pen(Stroke::scribble(at(300, 900), at(1500, 900))).glass_after_lift(260.0);
        assert!(g.missing * 5 < g.ink, "{name}: {} of {} pixels of ink do not show yet", g.missing, g.ink);
    }
}

/// A shape's edges come while it is drawn, though the app draws them far from the pen.
#[test]
fn a_shapes_far_edge_is_sent_before_the_lift() {
    let run = Scene::new(App::dark_grey().tool(Tool::Rectangle)).pen(Stroke::line(at(300, 700), at(1500, 1900))).run();
    let (edge, lift) = (to_panel(at(300, 1300)), run.pen.iter().find(|s| s.kind == Pen::Up).unwrap().t);
    assert!(run.updates().iter().any(|u| u.why == Why::Pen && u.back < lift && u.at.has(edge.0 as usize, edge.1 as usize)));
}

/// Without the pen path the ink waits for the page to be at rest.
#[test]
fn without_pen_eager_ink_is_late() {
    let ms = |on| Scene::new(App::plain()).set("pen_eager", on).pen(Stroke::line(at(300, 500), at(1500, 1900))).run().summary().pen_ms_median.unwrap();
    assert!(ms(0) > 4.0 * ms(1), "{} against {}", ms(0), ms(1));
}

#[test]
fn every_shade_comes_out() {
    for shade in [0, 16, 30, 64, 100, 143, 144, 180, 220, 236] {
        Scene::new(App::plain().shade(shade)).named(&format!("shade {shade}")).pen(Stroke::line(at(400, 600), at(1300, 900))).run().expect().complete();
    }
}

/// The moment of the driver's copy inside the call is not known, so no result may hang on it.
#[test]
fn complete_whenever_the_driver_copies() {
    for part in [0.0, 0.25, 0.5, 0.75, 1.0] {
        Scene::new(App::dark_grey()).named(&format!("copy at {part}")).copy_at(part).pen(Stroke::scribble(at(300, 1200), at(1500, 1200))).run().expect().complete().no_flash();
    }
}

#[test]
fn the_redraw_waits_for_the_pen_to_be_away() {
    let mut s = Scene::new(App::dark_grey());
    for k in 0..5 { s = s.pen(Stroke::line(at(300, 400 + 150 * k), at(900, 400 + 150 * k))).wait_ms(900); }
    let run = s.run();
    let last = run.pen.last().unwrap().t;
    let first_white = run.updates().iter().find(|u| u.why == Why::White).expect("no redraw at all").call;
    assert!(first_white >= last + 1.5, "strokes blinked {:.0} ms after the pen's last move, between two strokes", (first_white - last) * 1000.0);
}

/// What is taken to white gets its greys back soon.
#[test]
fn white_is_short() {
    let run = Scene::new(App::dark_grey()).pen(Stroke::line(at(300, 500), at(1500, 1900))).run();
    let t = |why| run.updates().iter().filter(|u| u.why == why).map(|u| u.call).fold(f64::NAN, f64::max);
    assert!(t(Why::Greys) - t(Why::White) < 0.4, "{:.0} ms", (t(Why::Greys) - t(Why::White)) * 1000.0);
}

#[test]
fn lost_pen_events_leave_no_gap() {
    let run = Scene::new(App::plain()).named("lost events").engine_held_ms(200).pen(Stroke::line(at(300, 500), at(1500, 2000)).over_ms(900)).run();
    assert!(run.world.lost > 0, "nothing was lost: the test tests nothing");
    run.expect().complete().counter("syn_dropped", |n| n > 0).pen_max_under_ms(320.0);
}

#[test]
fn a_page_dragged_by_the_pen_is_left_to_the_ordinary_path() {
    let mut s = Scene::new(App::plain().tool(Tool::Scroll));
    for k in 0..40 { s = s.page(at(150, 100 + 60 * k), at(1700, 130 + 60 * k), 0); }
    s.pen(Stroke::line(at(900, 1900), at(900, 700)).over_ms(1500)).run().expect().counter("pen_eager_scrolls", |n| n > 0).complete();
}

#[test]
fn a_dot_shows() { Scene::new(App::dark_grey()).pen(Stroke::dot(at(930, 1240))).run().expect().complete().all_pen_sent(); }

#[test]
fn the_edges_of_the_page() {
    Scene::new(App::dark_grey()).named("edges").pen(Stroke::through(&[at(0, 0), at(1859, 0), at(1859, 2479), at(0, 2479), at(0, 0)]).over_ms(1500)).run().expect().complete();
}

/// Same story, same updates, whatever ran before: the engine starts afresh each time.
#[test]
fn a_run_is_repeatable() {
    let one = |r: Run| serde_json::to_string(r.updates()).unwrap();
    let story = || Scene::new(App::dark_grey()).pen(Stroke::scribble(at(300, 900), at(1500, 900))).run();
    let first = one(story());
    Scene::new(App::plain().tool(Tool::Rectangle)).engine_held_ms(200).pen(Stroke::line(at(100, 100), at(1700, 2300))).run();
    assert_eq!(first, one(story()));
}

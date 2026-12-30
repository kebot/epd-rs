// SPDX-License-Identifier: AGPL-3.0-only
//! Exercise the tablet's actual prepare/send/undo code, without the simulator overlay.
use epd_sim::{at, scene::Tool, App, Scene, Stroke};

fn stroke() -> Stroke {
    Stroke::line(at(350, 650), at(1450, 650)).over_ms(700)
}

#[test]
fn device_trial_replays_early_and_returns_the_buffer_to_the_app() {
    for delay_ms in [34.0, 200.0] {
        let scene = Scene::new(App {
            delay_ms,
            ..App::plain()
        })
        .pen(stroke());
        let (base, before) = scene.clone().trace_ink(false);
        let (run, after) = scene.set("adaptive_trial", 1).trace_ink(false);
        run.expect().complete().no_flash();
        assert!(run.counter("adaptive_sends") >= 5);
        assert_eq!(base.world.panel.glass, run.world.panel.glass);
        assert_eq!(after.score.overlays, 0);
        assert_eq!(before.score.device_added_pixels, 0);
        assert!(after.score.device_added_pixels > 0);
        assert_eq!(after.score.outside_reference, 0);
        let early = |trace: &epd_sim::adaptive::Trace| {
            trace
                .samples
                .iter()
                .filter(|s| s.copied.unwrap() < s.app.unwrap())
                .count()
        };
        assert_eq!(early(&before), 0);
        assert!(early(&after) > after.samples.len() / 2);
    }
}

#[test]
fn a_long_diagonal_does_not_disable_the_rest_of_the_stroke() {
    for drawing_ms in [0.0, 3.5, 9.0] {
        let scene = Scene::new(App {
            delay_ms: 200.0,
            drawing_ms,
            ..App::plain()
        })
        .pen(Stroke::line(at(350, 650), at(1450, 1200)).over_ms(700));
        let (run, trace) = scene.set("adaptive_trial", 1).trace_ink(false);
        run.expect().complete().no_flash();
        assert!(run.counter("adaptive_sends") >= 10);
        let report = trace.report(&run);
        assert_eq!(report["missing_samples"], 0);
        assert!(report["glass_ms"]["median"].as_f64().unwrap() < 260.0);
        assert!(report["last_sample_glass_ms"].as_f64().unwrap() < 230.0);
        assert_eq!(report["nib_ms"]["samples"], trace.samples.len());
        assert!(run
            .updates()
            .iter()
            .filter(|u| u.why == epd_sim::panel::Why::Pen)
            .all(|u| u.at.w * u.at.h <= 65536));
    }
}

#[test]
fn immediate_first_picture_avoids_the_redraw_timeout() {
    let (run, trace) = Scene::new(App::plain())
        .drawing_ms(0.0)
        .pen(stroke())
        .set("adaptive_trial", 1)
        .trace_ink(false);
    run.expect().complete().no_flash();
    let first = trace.samples.first().unwrap();
    assert!(first.copied.unwrap() - first.app.unwrap() < 0.016);
    // Include the quality repair as well as pen and settle updates.
    let area: usize = run.updates().iter().map(|u| u.at.w * u.at.h).sum();
    assert!(area < 480_000, "submitted {area} pixels");
}

#[test]
fn a_tap_drawn_after_lift_uses_the_first_picture_without_inventing_ink() {
    let (run, trace) = Scene::new(App {
        delay_ms: 100.0,
        drawing_ms: 0.0,
        ..App::plain()
    })
    .pen(Stroke::dot(at(350, 650)).over_ms(12))
    .set("adaptive_trial", 1)
    .trace_ink(false);
    run.expect().complete().no_flash();
    let first = &trace.samples[0];
    assert!(first.copied.unwrap() - first.app.unwrap() < 0.016);
    assert_eq!(trace.score.device_added_pixels, 0);
}

#[test]
fn the_whole_nib_arrives_on_curves_and_at_pressure_changes() {
    let app = App {
        delay_ms: 100.0,
        ..App::plain()
    };
    for scene in [
        Scene::new(app.clone()).pen(Stroke::scribble(at(350, 650), at(1450, 650)).over_ms(700)),
        Scene::new(app.clone()).pen(Stroke::line(at(350, 650), at(1450, 1500)).over_ms(210)),
        Scene::new(app).pen(stroke()).pressure(
            |t| {
                if ((t * 6.0) as usize).is_multiple_of(2) {
                    3500
                } else {
                    1000
                }
            },
            |p| if p >= 2048 { 7 } else { 3 },
        ),
    ] {
        let (run, trace) = scene.set("adaptive_trial", 1).trace_ink(false);
        run.expect().complete().no_flash();
        let data = trace.report(&run);
        assert!(trace.score.device_added_pixels > 0);
        assert_eq!(trace.score.peak_visible_error, 0);
        assert_eq!(data["nib_ms"]["samples"], trace.samples.len());
        assert!(
            data["nib_ms"]["median"].as_f64().unwrap()
                <= data["glass_ms"]["median"].as_f64().unwrap() + 5.0
        );
    }
}

#[test]
fn explicit_black_pen_has_a_bounded_start_without_waiting_for_the_app() {
    let scene = Scene::new(App {
        delay_ms: 200.0,
        ..App::plain()
    })
    .pen(stroke());
    let (automatic, normal) = scene.clone().set("adaptive_trial", 1).trace_ink(false);
    let (fast, preview) = scene.set("adaptive_trial", 2).trace_ink(false);
    let first = &preview.samples[0];
    assert!(normal.samples[0].copied.unwrap() >= normal.samples[0].app.unwrap());
    assert!(first.copied.unwrap() - first.time < 0.020);
    assert!(first.nib.unwrap() < first.app.unwrap());
    assert_eq!(automatic.world.panel.glass, fast.world.panel.glass);
    assert_eq!(preview.score.peak_visible_error, 0);
    assert!(fast.updates().len() <= automatic.updates().len() + 4);
    fast.expect().complete().no_flash();
}

#[test]
fn fast_start_is_excluded_outside_the_canvas_and_for_other_apps() {
    use epd_sim::world::Signal;
    for s in [
        Scene::new(App::plain()).pen(Stroke::line(at(350, 70), at(1450, 70))),
        Scene::new(App::plain())
            .signal(Signal::App("other"))
            .pen(stroke()),
        Scene::new(App::plain()).set("pen_eager", 0).pen(stroke()),
        Scene::new(App::notes()).pen(stroke()),
        Scene::new(App::plain())
            .page(at(0, 0), at(1859, 2479), 0)
            .pen(stroke()),
    ] {
        let baseline = s.clone().run();
        let run = s.set("adaptive_trial", 2).run();
        assert_eq!(run.counter("adaptive_sends"), 0);
        assert_eq!(run.updates(), baseline.updates());
    }
}

#[test]
fn fast_start_repairs_temporary_marks_on_non_drawing_gestures() {
    for scene in [
        Scene::new(App::plain().tool(Tool::Scroll)).pen(stroke()),
        Scene::new(App::plain().tool(Tool::Rectangle))
            .pen(Stroke::line(at(350, 650), at(1450, 1300)).over_ms(700)),
        Scene::new(App::plain().shade(255)).pen(Stroke::dot(at(350, 650))),
    ] {
        let (run, trace) = scene.set("adaptive_trial", 2).trace_ink(false);
        assert!(trace.score.device_added_pixels > 0);
        run.expect().complete().no_flash();
    }
}

#[test]
fn device_scoring_detects_wrong_width_even_when_the_final_image_is_correct() {
    let (run, trace) = Scene::new(App {
        width: 1,
        delay_ms: 100.0,
        ..App::plain()
    })
    .pen(stroke())
    .set("adaptive_trial", 2)
    .trace_ink(false);
    assert!(trace.score.device_added_pixels > 0);
    assert!(trace.score.peak_visible_error > 0 && trace.score.error_pixel_ms > 0.0);
    run.expect().complete().no_flash();
}

#[test]
fn trial_stays_out_of_notes_and_non_ink_gestures() {
    for scene in [
        Scene::new(App::notes()).pen(stroke()),
        Scene::new(App::plain().tool(Tool::Rectangle))
            .pen(Stroke::line(at(350, 650), at(1450, 1300)).over_ms(700)),
        Scene::new(App::plain()).pen(Stroke::line(at(200, 80), at(1500, 80))),
        Scene::new(App::plain()).set("pen_eager", 0).pen(stroke()),
    ] {
        let trial = scene.set("adaptive_trial", 1).run();
        assert_eq!(trial.counter("adaptive_sends"), 0);
    }
}

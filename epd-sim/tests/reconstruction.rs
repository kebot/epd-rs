// SPDX-License-Identifier: AGPL-3.0-only
//! Opt-in reconstruction and prediction. A lower median alone does not pass.
use epd_sim::{
    adaptive::Mode::*,
    at,
    scene::Tool,
    world::{Flip, Op, Pen, Sample, Signal},
    App, Run, Scene, Stroke,
};

fn delayed(ms: f64) -> App {
    App {
        delay_ms: ms,
        ..App::plain()
    }
}
fn line() -> Stroke {
    Stroke::line(at(350, 650), at(1450, 650)).over_ms(700)
}
fn bend() -> Stroke {
    Stroke::through(&[at(350, 650), at(900, 650), at(900, 1200)]).over_ms(700)
}
fn stats(run: &Run) -> (f64, f64) {
    run.expect().complete().no_flash();
    let t = run.world.ink_trace().unwrap();
    let data = t.report(run);
    assert_eq!(data["missing_samples"], 0, "{data}");
    let g = &data["glass_ms"];
    println!(
        "{} {} median={} p90={} early={} overlays={} peak error={} area={}",
        run.name,
        data["mode"],
        g["median"],
        g["p90"],
        data["copied_before_app"],
        t.score.overlays,
        t.score.peak_visible_error,
        data["area"]
    );
    (g["median"].as_f64().unwrap(), g["p90"].as_f64().unwrap())
}

#[test]
fn replay_samples_earlier_without_changing_the_app() {
    for delay in [34.0, 100.0, 200.0] {
        for (shape, stroke) in [("line", line()), ("bend", bend())] {
            let scene = Scene::new(delayed(delay))
                .named(&format!("{shape} {delay}"))
                .pen(stroke);
            let baseline = scene.clone().adaptive(Baseline).run();
            let replay = scene.adaptive(Reconstruct).run();
            let (m, p) = stats(&baseline);
            let (r, q) = stats(&replay);
            assert!(r < m && q < p);
            assert_eq!(baseline.world.finished, replay.world.finished);
            let a = baseline.world.ink_trace().unwrap();
            let b = replay.world.ink_trace().unwrap();
            assert!(a
                .samples
                .iter()
                .map(|s| s.app)
                .eq(b.samples.iter().map(|s| s.app)));
            assert_eq!(b.score.outside_reference, 0);
            assert_eq!(b.score.peak_visible_error, 0);
            assert_eq!(b.score.repairs, 1);
        }
    }
}

#[test]
fn prediction_is_optional_and_retracted() {
    for stroke in [line(), bend()] {
        let scene = Scene::new(delayed(200.0)).pen(stroke);
        let base = stats(&scene.clone().adaptive(Reconstruct).run());
        for ms in [0, 6, 12] {
            let run = scene.clone().adaptive(Predict(ms)).run();
            let latency = stats(&run);
            let score = &run.world.ink_trace().unwrap().score;
            if ms == 0 {
                assert_eq!(latency, base);
                assert_eq!(score.predicted_pixels, 0);
            } else {
                assert!(score.predicted_pixels > 0);
            }
            assert_eq!(score.tip, None);
        }
    }
}

#[test]
fn pressure_uses_previous_observations_and_corrects_width_errors() {
    fn ramp(f: f64) -> i32 {
        if ((f * 6.0) as usize).is_multiple_of(2) {
            3500
        } else {
            1000
        }
    }
    let scene =
        Scene::new(delayed(100.0))
            .pen(line())
            .pressure(ramp, |p| if p >= 2048 { 7 } else { 3 });
    let fixed = scene.clone().adaptive(Reconstruct).run();
    let learned = scene.adaptive(Pressure).run();
    stats(&fixed);
    stats(&learned);
    let a = &fixed.world.ink_trace().unwrap().score;
    let b = &learned.world.ink_trace().unwrap().score;
    println!(
        "pressure correction: fixed {:.1} pixel-ms, learned {:.1} pixel-ms",
        a.error_pixel_ms, b.error_pixel_ms
    );
    assert!(a.peak_visible_error > 0 && a.longest_error_ms > 0.0);
    assert!(
        b.overlays > 0 && b.error_pixel_ms < a.error_pixel_ms,
        "fixed {} learned {}",
        a.error_pixel_ms,
        b.error_pixel_ms
    );
    for scene in [
        Scene::new(delayed(100.0)).pen(line()).pressure(ramp, |_| 5),
        Scene::new(delayed(100.0))
            .pen(line())
            .pressure(|f| (4096.0 * f) as i32, |p| 3 + 2 * (p / 1400)),
    ] {
        let run = scene.adaptive(Pressure).run();
        stats(&run);
        assert!(run.world.ink_trace().unwrap().score.overlays > 0);
    }
}

#[test]
fn abstain_on_non_ink_and_ineligible_input() {
    let diagonal = Stroke::line(at(350, 650), at(1450, 1300)).over_ms(700);
    for scene in [
        Scene::new(App::plain().tool(Tool::Rectangle)).pen(diagonal),
        Scene::new(App::plain().tool(Tool::Scroll)).pen(line()),
        Scene::new(App::plain().shade(255))
            .page(at(310, 600), at(1500, 700), 0)
            .pen(line()),
        Scene::new(App::plain()).tap(at(300, 70)),
        Scene::new(App::plain()).pen(Stroke::dot(at(300, 70))),
        Scene::new(App::notes()).pen(line()),
        Scene::new(App::plain()).set("pen_eager", 0).pen(line()),
        Scene::new(App::plain())
            .page(at(0, 0), at(1859, 2479), 0)
            .pen(line()),
        Scene::new(App::dark_grey()).pen(line()),
        Scene::new(App::plain())
            .signal(Signal::App("other"))
            .pen(line()),
    ] {
        let control = scene.clone().run();
        let run = scene.adaptive(Predict(12)).run();
        assert_eq!(run.world.ink_trace().unwrap().score.overlays, 0);
        assert_eq!(run.updates(), control.updates());
    }
}

#[test]
fn correction_survives_copy_timing_and_temperature() {
    for copy in [0.0, 0.5, 1.0] {
        for c in [12, 30] {
            let run = Scene::new(delayed(100.0))
                .pen(bend())
                .copy_at(copy)
                .celsius(c)
                .adaptive(Predict(12))
                .run();
            stats(&run);
            assert!(run.world.ink_trace().unwrap().score.overlays > 0);
        }
    }
}

#[test]
fn a_flat_rectangle_is_an_explicit_false_activation() {
    let run = Scene::new(delayed(100.0).tool(Tool::Rectangle))
        .pen(line())
        .adaptive(Reconstruct)
        .run();
    let trace = run.world.ink_trace().unwrap();
    assert_eq!(trace.report(&run)["non_ink_activations"], 1);
    // Same pixels as freehand. The tool is available to the scorer only.
    run.expect().complete().no_flash();
}

#[test]
fn object_drag_does_not_leave_a_trail() {
    let mut pen = vec![];
    let mut flips = vec![];
    for i in 0..=50 {
        let t = 1.2 + 0.01 * f64::from(i);
        let x = 600 + i * 5;
        pen.push(Sample {
            t,
            kind: if i == 0 { Pen::Down } else { Pen::Move },
            x,
            y: 800,
            pressure: 2000,
        });
        if i % 5 == 0 {
            let square = |left, shade| Op::Fill {
                at: epd_sim::panel::Rect {
                    x: left,
                    y: 770,
                    w: 60,
                    h: 60,
                },
                shade,
            };
            flips.push(Flip {
                t: t + 0.1,
                ops: vec![square(x as usize - 55, 255), square(x as usize - 30, 0)],
            });
        }
    }
    pen.push(Sample {
        t: 1.72,
        kind: Pen::Up,
        ..*pen.last().unwrap()
    });
    let run = Scene::recorded(App::plain(), pen, flips)
        .adaptive(Predict(12))
        .run();
    assert_eq!(run.world.ink_trace().unwrap().score.overlays, 0);
    run.expect().complete();
}

#[test]
fn reset_on_input_loss_and_app_switch() {
    let run = Scene::new(delayed(100.0))
        .engine_held_ms(200)
        .pen(line())
        .adaptive(Reconstruct)
        .run();
    assert!(run.world.lost > 0);
    let trace = run.world.ink_trace().unwrap();
    assert_eq!(trace.score.fallback, Some("Input lost"));
    assert_eq!(trace.score.overlays, 0);
    let run = Scene::new(delayed(100.0))
        .pen(line())
        .signal(Signal::App("other"))
        .adaptive(Reconstruct)
        .run();
    let score = &run.world.ink_trace().unwrap().score;
    assert!(score.overlays > 0 && score.repairs == 1);
    assert_eq!(score.fallback, Some("App ineligible"));
    run.expect().complete();
}

#[test]
fn variable_delays_turns_crossings_and_late_frames_settle() {
    let app = App {
        swing_ms: 70.0,
        tail_ms: 150.0,
        ..delayed(100.0)
    };
    for stroke in [
        Stroke::through(&[at(350, 650), at(1100, 650), at(420, 650)]).over_ms(900),
        Stroke::through(&[at(350, 650), at(900, 1200), at(350, 1200), at(900, 650)]).over_ms(1000),
        Stroke::scribble(at(350, 650), at(1450, 650)),
        Stroke::through(
            &(0..=48)
                .map(|k| {
                    let t = std::f64::consts::TAU * k as f64 / 48.0;
                    at(
                        900 + (300.0 * t.cos()) as i32,
                        900 + (300.0 * t.sin()) as i32,
                    )
                })
                .collect::<Vec<_>>(),
        )
        .over_ms(1000),
    ] {
        let run = Scene::new(app.clone())
            .pen(stroke)
            .adaptive(Predict(12))
            .run();
        run.expect().complete().no_flash();
        let trace = run.world.ink_trace().unwrap();
        assert!(trace.score.peak_history <= 256);
        assert!(trace.score.tip.is_none());
    }
}

#[test]
fn held_out_timing_replay_keeps_the_final_page() {
    let rec = epd_sim::recording::Recording::parse(include_str!("../recordings/plain-quick.txt"))
        .unwrap();
    let base = rec.scene().run();
    let adaptive = rec.scene().adaptive(Reconstruct).run();
    assert_eq!(adaptive.world.panel.glass, base.world.panel.glass);
    assert_eq!(adaptive.summary().flashes, base.summary().flashes);
    let score = &adaptive.world.ink_trace().unwrap().score;
    println!(
        "plain-quick replay: {} overlays, {} repairs",
        score.overlays, score.repairs
    );
}

// The app draws a few delayed segments, then stalls or replaces them with a page.
fn interrupted(change: Option<Op>) -> Scene {
    let mut pen = vec![];
    let mut flips = vec![];
    for n in 0..=170 {
        let t = 1.2 + n as f64 * 0.004;
        let y = 1500 - n * 4;
        pen.push(Sample {
            t,
            kind: if n == 0 { Pen::Down } else { Pen::Move },
            x: 650,
            y,
            pressure: 2000,
        });
        if n <= 50 && n % 5 == 0 {
            flips.push(Flip {
                t: t + 0.1,
                ops: vec![Op::Line {
                    a: (650, (y + 20).min(1500)),
                    b: (650, y),
                    width: 5,
                    shade: 0,
                }],
            });
        }
    }
    if let Some(op) = change {
        flips.push(Flip {
            t: 1.55,
            ops: vec![op],
        });
    }
    pen.push(Sample {
        t: 1.9,
        kind: Pen::Up,
        ..*pen.last().unwrap()
    });
    Scene::recorded(App::plain(), pen, flips)
}

#[test]
fn stale_ink_never_confirms_itself_and_is_removed() {
    let erased = Op::Fill {
        at: epd_sim::panel::Rect {
            x: 630,
            y: 750,
            w: 50,
            h: 800,
        },
        shade: 255,
    };
    let menu = Op::Fill {
        at: epd_sim::panel::Rect {
            x: 100,
            y: 100,
            w: 300,
            h: 200,
        },
        shade: 0,
    };
    for (change, reason) in [
        (None, None),
        (Some(erased), Some("Confirmed ink disappeared")),
        (Some(menu), Some("Page changed away from the pen")),
    ] {
        let run = interrupted(change).adaptive(Reconstruct).run();
        let trace = run.world.ink_trace().unwrap();
        assert_eq!(trace.score.fallback, reason);
        assert!(trace.score.overlays > 0);
        assert!(trace.estimates.iter().all(|e| e.through <= 1.401));
        assert_eq!(trace.score.repairs, 1);
        run.expect().complete().no_flash();
    }
}

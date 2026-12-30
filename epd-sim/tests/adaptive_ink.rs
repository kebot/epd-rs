// SPDX-License-Identifier: AGPL-3.0-only
//! Run with `cargo test -p epd-sim --test adaptive_ink -- --nocapture`.
use epd_sim::{adaptive::Trace, at, scene::Tool, App, Scene, Stroke};

fn paired(scene: Scene) -> Trace {
    let (baseline, before) = scene.trace_ink(false);
    let (observed, after) = scene.trace_ink(true);
    assert!(before.estimates.is_empty());
    assert_eq!(before.samples, after.samples);
    assert_eq!(baseline.updates(), observed.updates());
    assert_eq!(baseline.world.panel.glass, observed.world.panel.glass);
    assert_eq!(baseline.counters, observed.counters);
    after
}

fn percentiles(values: impl Iterator<Item = f64>) -> (f64, f64) {
    let ms: Vec<_> = values.map(|s| s * 1000.0).collect();
    let at = |q| epd_sim::report::percentile(&ms, q);
    (at(0.5), at(0.9))
}

fn line() -> Stroke {
    Stroke::line(at(350, 650), at(1450, 650)).over_ms(700)
}

#[test]
fn progress_and_latency_on_blank_paper() {
    println!("ms: shape delay | first candidate | median app copy glass | p90 glass | max progress error | candidate pictures");
    for delay_ms in [34.0, 100.0, 200.0] {
        let bend = Stroke::through(&[at(350, 650), at(900, 650), at(900, 1200)]).over_ms(700);
        for (shape, stroke) in [("line", line()), ("bend", bend)] {
            let trace = paired(
                Scene::new(App {
                    delay_ms,
                    ..App::plain()
                })
                .pen(stroke),
            );
            let points = &trace.samples;
            assert!(!points.is_empty());
            for p in points {
                assert!(!p.preexisting);
                assert!(
                    p.time <= p.app.unwrap()
                        && p.app.unwrap() <= p.copied.unwrap()
                        && p.copied.unwrap() <= p.glass.unwrap(),
                    "{p:?}"
                );
            }
            let candidates: Vec<_> = trace.estimates.iter().filter(|e| e.candidate).collect();
            assert!(
                candidates.len() >= 5,
                "observer abstained too often: {:?}",
                trace.estimates
            );
            let first = 1000.0 * (candidates[0].time - points[0].time);
            let mut max_error = 0.0_f64;
            for e in &candidates {
                let expected = points.iter().rfind(|p| p.app.unwrap() <= e.time).unwrap();
                max_error = max_error.max((expected.time - e.through).abs() * 1000.0);
                assert_eq!(e.width, 5);
            }
            let app = percentiles(points.iter().map(|p| p.app.unwrap() - p.time));
            let copy = percentiles(points.iter().map(|p| p.copied.unwrap() - p.time));
            let glass = percentiles(points.iter().map(|p| p.glass.unwrap() - p.time));
            println!("{shape} {delay_ms:3} | {first:5.1} | {:5.1} {:5.1} {:5.1} | {:5.1} | {max_error:.1} | {}", app.0, copy.0, glass.0, glass.1, candidates.len());
            assert!(
                max_error <= 25.0 + 1e-6,
                "more than one compositor picture behind"
            );
        }
    }
}

#[test]
fn distinguish_diagonal_rectangle_but_report_identical_horizontal_pixels() {
    let diagonal = Stroke::line(at(350, 650), at(1450, 1300)).over_ms(700);
    let rect = App::plain().tool(Tool::Rectangle);
    // A diagonal line has the same pen events but a continuous band of ink.
    let ink = paired(Scene::new(App::plain()).pen(diagonal.clone()));
    assert!(ink.estimates.iter().any(|e| e.candidate));
    let trace = paired(Scene::new(rect.clone()).pen(diagonal));
    assert!(!trace.estimates.iter().any(|e| e.candidate));
    // Dragging a zero-height rectangle produces the same dark pixels as a line.
    // No read-only classifier can recover the app's tool from that evidence.
    let ambiguous = paired(Scene::new(rect).pen(line()));
    let ink = paired(Scene::new(App::plain()).pen(line()));
    assert_eq!(ambiguous.estimates, ink.estimates);
    assert!(ambiguous.estimates.iter().any(|e| e.candidate));
}

#[test]
fn old_ink_is_ambiguous_even_when_it_matches_the_entire_path() {
    let trace = paired(
        Scene::new(App::plain())
            .page(at(340, 648), at(1460, 653), 0)
            .pen(line()),
    );
    assert!(trace
        .samples
        .iter()
        .all(|p| p.preexisting && p.glass.is_none()));
    assert!(trace.estimates.is_empty());
}

#[test]
fn observer_preserves_updates_at_three_driver_copy_times_in_the_cold() {
    for fraction in [0.0, 0.5, 1.0] {
        let scene = Scene::new(App {
            width: 3,
            ..App::plain()
        })
        .pen(line())
        .copy_at(fraction)
        .celsius(12);
        let trace = paired(scene);
        assert!(trace.estimates.iter().any(|e| e.candidate && e.width == 3));
        assert!(trace.samples.iter().all(|p| p.glass.is_some()));
    }
}

#[test]
fn no_evidence_from_stationary_or_ineligible_input() {
    for scene in [
        Scene::new(App::plain()).pen(Stroke::dot(at(350, 650))),
        Scene::new(App::notes()).pen(line()),
        Scene::new(App::plain()).set("pen_eager", 0).pen(line()),
    ] {
        assert!(paired(scene).estimates.is_empty());
    }
}

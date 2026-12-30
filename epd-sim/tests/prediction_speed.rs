// SPDX-License-Identifier: AGPL-3.0-only
//! Keep cold start, steady motion and the last sample separate. Whole-stroke
//! medians hide a missed lift, and excluding unserved samples hides regressions.
use epd_engine::adaptive::{raster_line, Observer, Pen, Sample};
use epd_sim::{adaptive::Mode, at, panel::W, App, Scene, Stroke};
use std::collections::BTreeSet;

fn history(xs: &[i32]) -> Observer {
    let mut observer = Observer::default();
    for (n, &x) in xs.iter().enumerate() {
        observer.pen(Sample {
            t: 1.0 + n as f64 * 0.0040,
            x,
            y: 600,
            pressure: 2000,
            kind: if n == 0 { Pen::Down } else { Pen::Move },
        });
    }
    assert!(observer.inspect(1.158, |_| 15, false).is_none());
    observer
}

fn strip(end: usize, radius: usize) -> impl Fn(usize) -> u8 {
    move |i| {
        if (100..=end).contains(&(i % W)) && (i / W).abs_diff(600) <= radius {
            0
        } else {
            15
        }
    }
}

#[test]
fn first_picture_is_bounded_and_cannot_extrapolate() {
    let xs: Vec<_> = (100..300).step_by(5).collect();
    let mut o = history(&xs);
    assert!(o.inspect(1.16, strip(120, 2), false).unwrap().candidate);
    let path = o.pending();
    assert!(path.len() > 1 && path.last().unwrap().x <= 184);
    assert!(path.last().unwrap().t - path[0].t <= 0.050);
    assert!(!o.can_predict());
    assert!(o.inspect(1.17, strip(120, 2), false).is_none());
    assert!(!o.can_predict());
    assert!(o.inspect(1.172, strip(145, 2), false).unwrap().candidate);
    assert!(o.can_predict());
    assert_eq!(o.pending().last().unwrap().x, 295);
    assert!(o.lift(1.175));
    assert!(!o.can_predict());
    assert!(o.expired(1.216));
}

#[test]
fn one_picture_of_dots_a_reversal_or_a_broad_mark_is_insufficient() {
    let xs = [100, 105, 110, 115, 120, 125];
    let dots = |i: usize| {
        if (i % W).is_multiple_of(5) {
            strip(120, 2)(i)
        } else {
            15
        }
    };
    assert!(!history(&xs).inspect(1.16, dots, false).unwrap().candidate);
    let mut reverse = history(&[100, 110, 105, 115, 120, 125]);
    assert!(
        !reverse
            .inspect(1.16, strip(120, 2), false)
            .unwrap()
            .candidate
    );
    assert!(
        !history(&xs)
            .inspect(1.16, strip(120, 4), false)
            .unwrap()
            .candidate
    );
}

#[test]
fn accelerated_segments_have_the_same_round_caps_as_disc_stamping() {
    for width in 1..=25 {
        for (dx, dy) in [(0i32, 0i32), (0, 7), (-8, 0), (0, -5), (9, 0)] {
            let mut expected = BTreeSet::new();
            for i in 0..=dx.abs().max(dy.abs()) {
                for y in -width..=width {
                    for x in -width..=width {
                        if 4 * (x * x + y * y) <= width * width {
                            expected.insert((x + i * dx.signum(), y + i * dy.signum()));
                        }
                    }
                }
            }
            let mut actual = BTreeSet::new();
            raster_line((0, 0), (dx, dy), width, |x, y| {
                assert!(actual.insert((x, y)));
            });
            assert_eq!(actual, expected);
        }
    }
}

#[test]
fn delayed_strokes_reach_the_tip_without_an_extra_full_refresh() {
    for delay_ms in [100.0, 200.0] {
        for bend in [false, true] {
            let end = if bend { at(900, 1200) } else { at(1450, 650) };
            let stroke = Stroke::through(&[at(350, 650), at(900, 650), end]).over_ms(700);
            let scene = Scene::new(App {
                delay_ms,
                ..App::plain()
            })
            .pen(stroke);
            for (device, mode) in [(1, Mode::Baseline), (0, Mode::Predict(12))] {
                let run = scene
                    .clone()
                    .set("adaptive_trial", device)
                    .adaptive(mode)
                    .run();
                run.expect().complete().no_flash();
                let t = run.world.ink_trace().unwrap();
                let report = t.report(&run);
                let last = t.samples.last().unwrap();
                let end_ms = 1000.0 * (last.glass.unwrap() - last.time);
                let p90 = report["glass_ms"]["p90"].as_f64().unwrap();
                println!("{mode:?} device={device} delay={delay_ms} bend={bend} P90={p90} last={end_ms:.1}");
                assert_eq!(report["missing_samples"], 0);
                assert_eq!(report["already_dark"], 0);
                assert_eq!(report["peak_visible_error"], 0);
                assert_eq!(report["glass_ms"]["samples"], 227);
                assert!(end_ms < 210.0 && p90 < delay_ms + 170.0);
                if device == 0 {
                    assert!(report["first_candidate_ms"].as_f64().unwrap() < delay_ms + 35.0);
                }
            }
        }
    }
}

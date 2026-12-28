// SPDX-License-Identifier: AGPL-3.0-only
//! Strokes recorded on the tablet, played through the engine here: the delay from pen to update must come out as it was
//! measured there, with the C engine. Nothing in the simulator was fitted to these numbers.
use epd_sim::{engine::Kind, recording::Recording, report::percentile};

/// app, go103_flight_ms, median and slowest tenth in ms on the tablet (2026-12-26, 8 strokes each)
const TABLET: &[(&str, i32, f64, f64)] = &[
    ("plain", 60, 90.0, 120.0), ("plain", 30, 67.0, 96.0), ("plain", 12, 49.0, 75.0), ("plain", 0, 58.0, 84.0),
    ("ink", 60, 65.0, 126.0), ("ink", 30, 47.0, 94.0), ("ink", 12, 32.0, 89.0), ("ink", 0, 34.0, 77.0),
    ("notes", 60, 39.8, 61.7), ("notes", 12, 9.2, 19.9),
];

fn replay(kind: Kind, app: &str, recorded: i32, hold: i32) -> (f64, f64) {
    let file = format!("{}/recordings/{app}-hold{recorded}.txt", env!("CARGO_MANIFEST_DIR"));
    let rec = Recording::parse(&std::fs::read_to_string(file).unwrap()).unwrap();
    let run = rec.scene().drawing_ms(0.0).engine(kind).set("go103_flight_ms", hold).run();
    let ms: Vec<f64> = rec.delays(&run).into_iter().map(|d| d.expect("a sample was never sent") * 1000.0).collect();
    (percentile(&ms, 0.5), percentile(&ms, 0.9))
}

#[test]
fn delays_are_the_tablets() {
    for &(app, hold, median, p90) in TABLET {
        let (m, p) = replay(Kind::C, app, hold, hold);
        assert!((m - median).abs() <= 10.0, "{app}, hold {hold}: median {m:.0} ms here, {median} on the tablet");
        assert!((p - p90).abs() <= p90 * 0.2, "{app}, hold {hold}: slowest tenth {p:.0} ms here, {p90} on the tablet");
    }
}

/// The question the simulator is for: what would another setting do? Strokes recorded at 60 ms, played at 12.
#[test]
fn a_shorter_hold_is_foretold() {
    for app in ["plain", "ink", "notes"] {
        let gain = replay(Kind::from_env(), app, 60, 60).0 - replay(Kind::from_env(), app, 60, 12).0;
        assert!((15.0..=45.0).contains(&gain), "{app}: {gain:.0} ms quicker here; the tablet gained 41 (plain), 33 (ink) and 31 (notes), the app's own pace changing too");
    }
}

/// The same recorded strokes through both engines.
#[test]
fn rust_is_as_quick_as_c() {
    for &(app, hold, ..) in TABLET {
        let (c, r) = (replay(Kind::C, app, hold, hold), replay(Kind::Rust, app, hold, hold));
        println!("{app:5} hold {hold:2}: C {:.1} / {:.1} ms, Rust {:.1} / {:.1} ms", c.0, c.1, r.0, r.1);
        assert!(r.0 <= c.0 + 3.0 && r.1 <= c.1 + 10.0, "{app}, hold {hold}: C {c:.1?} ms, Rust {r:.1?}");
    }
}

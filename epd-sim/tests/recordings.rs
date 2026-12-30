// SPDX-License-Identifier: AGPL-3.0-only
//! Strokes recorded on the tablet, played through the engine here.
use epd_sim::{recording::Recording, report::percentile};

fn replay(app: &str, recorded: i32, hold: i32) -> (f64, f64) {
    let file = format!("{}/recordings/{app}-hold{recorded}.txt", env!("CARGO_MANIFEST_DIR"));
    let rec = Recording::parse(&std::fs::read_to_string(file).unwrap()).unwrap();
    let run = rec.scene().drawing_ms(0.0).set("go103_flight_ms", hold).run();
    let ms: Vec<f64> = rec.delays(&run).into_iter().map(|d| d.expect("a sample was never sent") * 1000.0).collect();
    (percentile(&ms, 0.5), percentile(&ms, 0.9))
}

/// The question the simulator is for: what would another setting do? Strokes recorded at 60 ms, played at 12.
#[test]
fn a_shorter_hold_is_foretold() {
    for app in ["plain", "ink", "notes"] {
        let gain = replay(app, 60, 60).0 - replay(app, 60, 12).0;
        assert!((15.0..=45.0).contains(&gain), "{app}: {gain:.0} ms quicker here; the tablet gained 41 (plain), 33 (ink) and 31 (notes), the app's own pace changing too");
    }
}

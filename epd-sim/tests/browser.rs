// SPDX-License-Identifier: AGPL-3.0-only
//! Excalidraw in the browser: its ink comes long after the pen, in bursts, the end of a stroke after the lift.
use epd_sim::{at, engine::Kind, recording::Recording, App, Run, Scene, Stroke};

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
#[ignore = "the engine does not follow late ink yet"]
fn late_ink_goes_when_the_app_shows_it() {
    let all = TABLET.map(|(name, _)| { let (r, l) = replay(Kind::Rust, name); println!("{name}: {:.2} late, longest {:.0} ms, {} updates", l.0, l.1, r.updates().len()); assert!(r.updates().iter().all(|u| !u.full)); l });
    assert!(all.iter().all(|l| l.0 <= 0.05 && l.1 <= 150.0), "{all:.2?}");
}
/// Handwriting, long lines, dots, over ink that is there already.
#[test]
#[ignore = "the engine does not follow late ink yet"]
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

// SPDX-License-Identifier: AGPL-3.0-only
//! Quick strokes one after the other, recorded on the tablet: the new one must not wait for the ones before it.
use epd_sim::{at, engine::Kind, panel::Why, recording::Recording, report::percentile, App, Run, Scene, Stroke};

/// Android names a picture's buffer before it draws into it. An engine that looks at once sees the picture before the last,
/// sends it, and sends all of it again: on the tablet 17 to 19 of a stroke's 20 to 22 updates went to older strokes.
#[test]
fn ink_goes_with_the_picture_that_brings_it() {
    for name in ["ink-quick1", "ink-quick2", "plain-quick"] {
        let rec = Recording::parse(&std::fs::read_to_string(format!("{}/recordings/{name}.txt", env!("CARGO_MANIFEST_DIR"))).unwrap()).unwrap();
        let run = rec.scene().engine(Kind::Rust).run();
        let w: Vec<f64> = rec.waits(&run).into_iter().map(|d| d.expect("ink never sent") * 1000.0).collect();
        let pen = run.updates().iter().filter(|u| u.why == Why::Pen).count();
        println!("{name}: picture to update {:.0} / {:.0} / {:.0} ms, {pen} updates", percentile(&w, 0.5), percentile(&w, 0.9), percentile(&w, 1.0));
        for (s, w) in rec.pen.iter().filter(|s| matches!(s.kind, epd_sim::engine::Pen::Down | epd_sim::engine::Pen::Move)).zip(&w).filter(|(_, w)| **w > 60.0) { println!("  {:.0} {},{}: {w:.0}", Run::ms(s.t), s.x, s.y); }
        assert!(percentile(&w, 0.9) <= 30.0, "{name}: {:.0} ms", percentile(&w, 0.9));
    }
}
/// Nothing happens: nothing is looked at. On the tablet the engine read the whole screen eight times a second, for ever.
#[test]
fn a_still_screen_is_left_alone() {
    let run = Scene::new(App::plain()).engine(Kind::Rust).pen(Stroke::line(at(300, 300), at(900, 300))).wait_ms(12_000).run();
    let late = run.world.looks.iter().filter(|l| Run::ms(l.0) > 6000.0).count();
    assert_eq!(late, 0, "looks at the whole screen");
}

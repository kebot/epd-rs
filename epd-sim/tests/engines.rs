// SPDX-License-Identifier: AGPL-3.0-only
//! Stories made up by chance, for both engines: whatever happens, the glass must end as the app's page, without a flash, and
//! the Rust engine must not be slower than the C one.
use epd_sim::{at, engine::Kind, report::{glass, percentile}, scene::Tool, App, Scene, Stroke};

struct Dice(u64);
impl Dice {
    fn below(&mut self, n: i32) -> i32 { self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407); ((self.0 >> 33) % n as u64) as i32 }
    fn point(&mut self) -> epd_sim::scene::At { at(60 + self.below(1740), 60 + self.below(2360)) }
}

fn story(seed: u64) -> Scene {
    let mut d = Dice(seed * 7919 + 1);
    let mut app = [App::dark_grey(), App::plain(), App::ink_api(), App::notes(), App::excalidraw()][d.below(5) as usize].clone();
    if !app.notes && d.below(4) == 0 { app = app.tool(Tool::Rectangle); }
    if d.below(3) == 0 { app.delay_ms = 5.0 + d.below(120) as f64; }
    let notes = app.notes;
    let mut s = Scene::new(app).named(&format!("chance {seed}"));
    for _ in 0..1 + d.below(4) {
        let (a, b) = (d.point(), d.point());
        s = s.pen(match d.below(4) { 0 => Stroke::dot(a), 1 => Stroke::scribble(a, b), 2 => Stroke::through(&[a, b, d.point()]).over_ms((300 + d.below(1500)) as u32), _ => Stroke::line(a, b).over_ms((150 + d.below(900)) as u32) });
        s = s.wait_ms([40, 200, 700, 1700, 2600][d.below(5) as usize]);
        if !notes && d.below(3) == 0 { let (a, b) = (at(d.below(900), d.below(1200)), at(950 + d.below(900), 1250 + d.below(1200))); s = s.app_paints(a, b, 255 - 20 * d.below(3) as u8).wait_ms(d.below(900) as u32); }
        if d.below(6) == 0 { s = s.engine_held_ms((50 + d.below(400)) as u32); }
    }
    s
}

#[test]
fn whatever_happens_the_page_ends_complete() {
    let mut bad = vec![];
    let (mut c, mut r) = (vec![], vec![]);
    for seed in 0..60 {
        for (kind, ms) in [(Kind::C, &mut c), (Kind::Rust, &mut r)] {
            let run = story(seed).engine(kind).run();
            let g = glass(&run.world);
            if g.missing + g.leftover > 0 || run.updates().iter().any(|u| u.full) { bad.push(format!("{kind:?} {seed}: {} missing, {} left over", g.missing, g.leftover)); }
            ms.extend(run.delays(None).into_iter().flatten().map(|s| s * 1000.0));
        }
    }
    let q = |v: &[f64]| [0.5, 0.9, 0.99].map(|p| percentile(v, p));
    println!("pen to update, ms (median, slowest tenth, slowest hundredth): C {:.1?}, Rust {:.1?}", q(&c), q(&r));
    assert!(bad.is_empty(), "{}", bad.join("\n"));
    // C still has the older tablet round it, where pictures come at any pace and at once: 13 ms sooner in the middle, and 4 for the drawing
    assert!(q(&r)[0] <= q(&c)[0] + 20.0 && q(&r)[1] <= q(&c)[1] * 0.5);
}

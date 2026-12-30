// SPDX-License-Identifier: AGPL-3.0-only
//! epdctl: the simulator from the command line. JSON on stdout, words on stderr.
use epd_sim::{panel::RULES, recording::Recording, report::{self, Layer, SceneFile, PAGE}, Scene};
use std::{path::{Path, PathBuf}, process::exit, str::FromStr};

const HELP: &str = "epdctl: the Go 10.3's display engine on a simulated panel

  epdctl test [FILE or DIR]...            run scenes and check what they expect (default: scenes/)
  epdctl run SCENE                        one scene: numbers and every update
  epdctl explain SCENE X Y                why that spot on the page looks as it does
  epdctl render SCENE LAYER OUT.png       LAYER: app, driver, glass, diff; --at MS (default: the end)
  epdctl view SCENE OUT.html              a page to step through it
  epdctl replay RECORDING                 strokes recorded on the tablet; only their timing is judged
  epdctl trial SCENE                       compare eager ink, tablet trial and explicit plain black pen
  epdctl adaptive SCENE                    compare baseline, observation, reconstruction, pressure and prediction
  epdctl model                            what the simulator knows of the driver, and how surely

  --ink MODE      for view/render: baseline, observe, reconstruct, pressure, predict6, predict12

  --set KEY=N     a setting of epd.conf for this run (go103_flight_ms, pen_idle_full_ms, pen_eager, ink_min_ms, predict_ms)
  --copy-at F     when in the call the driver copies the picture, 0 to 1 (default 1, the worst)

Exit: 0 good, 1 a check failed, 2 wrong use. The same input always gives the same output.";

fn stop(msg: &str) -> ! { eprintln!("epdctl: {msg}"); exit(2) }

fn main() {
    let (mut words, mut set, mut copy, mut when) = (vec![], vec![], None, None);
    use epd_sim::adaptive::Mode::*;
    let modes = [("baseline",Baseline),("observe",Observe),("reconstruct",Reconstruct),("pressure",Pressure),("predict6",Predict(6)),("predict12",Predict(12))];
    let mut ink = None;
    let mut it = std::env::args().skip(1);
    while let Some(a) = it.next() {
        let mut val = |what: &str| it.next().unwrap_or_else(|| stop(&format!("{a} needs {what}")));
        match a.as_str() {
            "--set" => { let v = val("KEY=N"); let Some((k, n)) = v.split_once('=').and_then(|(k, n)| Some((k.to_string(), n.parse::<i32>().ok()?))) else { stop(&format!("--set {v}: write KEY=N with a whole number")) }; set.push((k, n)) }
            "--copy-at" => copy = Some(val("a number").parse::<f64>().ok().filter(|v| (0.0..=1.0).contains(v)).unwrap_or_else(|| stop("--copy-at takes 0 to 1"))),
            "--at" => when = Some(val("milliseconds").parse::<f64>().unwrap_or_else(|_| stop("--at takes milliseconds"))),
            "--ink" => {
                let name = val("mode");
                ink = Some(modes.iter().find(|m| m.0 == name).unwrap_or_else(|| stop("unknown --ink mode, see help")).1);
            }
            "-h" | "--help" | "help" => { println!("{HELP}"); return }
            f if f.starts_with("--") => stop(&format!("no option {f}; see epdctl help")),
            _ => words.push(a),
        }
    }
    let tune = |mut s: Scene| {
        for (k, v) in &set { s = s.set(k, *v) }
        if let Some(c) = copy { s = s.copy_at(c) }
        if let Some(m) = ink { s = s.adaptive(m) }
        s
    };
    let load = |p: &str| { let (f, s) = SceneFile::load(Path::new(p)).unwrap_or_else(|e| stop(&e)); (f, tune(s)) };
    let go = |s: &Scene| s.run_seen(&[], &mut |_| {}).unwrap_or_else(|e| stop(&e));
    let show = |v: serde_json::Value| println!("{}", serde_json::to_string_pretty(&v).unwrap());
    let w: Vec<&str> = words.iter().map(String::as_str).collect();
    if ink.is_some() && !matches!(w.first(), Some(&"view" | &"render")) {
        stop("--ink is for view and render. Use adaptive SCENE to compare all modes")
    }
    match w.as_slice() {
        ["trial", path] => {
            let scene = load(path).1;
            let results = [0,1,2].map(|enabled| {
                let run = go(&scene.clone().set("adaptive_trial", enabled).adaptive(Baseline));
                let mut report = run.world.ink_trace().unwrap().report(&run);
                report["mode"] = ["Eager", "ObserveFirst", "PlainBlackPen"][enabled as usize].into();
                report
            });
            show(serde_json::json!(results));
        }
        ["adaptive", path] => {
            let scene = load(path).1;
            let results = modes.map(|(_, mode)| {
                let run = go(&scene.clone().adaptive(mode));
                run.world.ink_trace().unwrap().report(&run)
            });
            show(serde_json::json!(results));
        }
        ["test", rest @ ..] => {
            let mut files: Vec<PathBuf> = vec![];
            let home = Path::new(env!("CARGO_MANIFEST_DIR")).join("scenes");
            for p in if rest.is_empty() { vec![home] } else { rest.iter().map(PathBuf::from).collect() } {
                if p.is_dir() { let mut d: Vec<_> = std::fs::read_dir(&p).unwrap().map(|e| e.unwrap().path()).filter(|p| p.extension().is_some_and(|e| e == "toml")).collect(); d.sort(); files.extend(d) } else { files.push(p) }
            }
            if files.is_empty() { stop("no scenes found") }
            let mut bad = 0;
            let out: Vec<_> = files.iter().map(|p| {
                let (f, s) = load(&p.to_string_lossy());
                let sum = go(&s).summary();
                let no = f.expect.failures(&sum);
                eprintln!("{} {}{}", if no.is_empty() { "ok  " } else { "FAIL" }, sum.name, no.iter().map(|n| format!("\n       {n}")).collect::<String>());
                bad += !no.is_empty() as usize;
                serde_json::json!({ "scene": p, "about": f.about.trim(), "ok": no.is_empty(), "failed": no, "numbers": sum })
            }).collect();
            show(serde_json::json!({ "scenes": out.len(), "failed": bad, "engine": "epd-engine", "results": out }));
            exit((bad > 0) as i32)
        }
        ["run", s] => { let r = go(&load(s).1); show(serde_json::json!({ "numbers": r.summary(), "updates": r.updates() })) }
        ["explain", s, x, y] => { let (Ok(x), Ok(y)) = (x.parse(), y.parse()) else { stop("X and Y are pixels on the page") }; if !(0..1860).contains(&x) || !(0..2480).contains(&y) { stop("the page is 1860 across and 2480 down") } print!("{}", go(&load(s).1).explain((x, y))) }
        ["render", s, layer, out] => {
            let (layer, scene) = (Layer::from_str(layer).unwrap_or_else(|e| stop(&e)), load(s).1);
            let mut img = vec![];
            match when { Some(ms) => { scene.run_seen(&[ms], &mut |w| img = report::png(w, layer, PAGE, 1)).unwrap_or_else(|e| stop(&e)); } None => img = report::png(&go(&scene).world, layer, PAGE, 1) }
            report::write(&PathBuf::from(out), &img).unwrap_or_else(|e| stop(&e));
            show(serde_json::json!({ "written": out }))
        }
        ["view", s, out] => { let h = report::page(&load(s).1).unwrap_or_else(|e| stop(&e)); report::write(&PathBuf::from(out), h.as_bytes()).unwrap_or_else(|e| stop(&e)); show(serde_json::json!({ "written": out })) }
        ["replay", f] => {
            let rec = std::fs::read_to_string(f).map_err(|e| format!("{f}: {e}")).and_then(|t| Recording::parse(&t)).unwrap_or_else(|e| stop(&e));
            let r = go(&tune(rec.scene().named(f)));
            show(serde_json::json!({ "numbers": r.summary_with(rec.delays(&r)) }))
        }
        ["model"] => show(serde_json::to_value(RULES).unwrap()),
        [] => { eprintln!("{HELP}"); exit(2) }
        w => stop(&format!("do not know {:?}; see epdctl help", w.join(" "))),
    }
}

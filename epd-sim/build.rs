// SPDX-License-Identifier: AGPL-3.0-only
//! Takes the pen path's functions, word for word, out of epdbridge.c and compiles them with csrc/shim.c, which stands in for
//! the tablet. EPD_ENGINE_C=<file> tests another version of the engine.
use std::{collections::HashSet, env, fs, path::PathBuf, process::Command};

/// Lines that declare the engine's own state and settings, found by the name of one variable on them.
const VARS: &[&str] = &[
    "cfg_ink_min_ms", "plot_last_flush", "cfg_flight_ms", "cfg_go103_flight", "cfg_pen_eager", "pe_ring", "pe_at", "pe_look_at",
    "tile_pen_at", "pe_off", "pen_resyncs", "cfg_ink_threads", "plot_box_busy", "pe_fast", "plot_bw", "bw_save", "pe_lost_x", "pen_ev_at",
    "cfg_pen_idle_full", "pe_q", "TILE", "tile_ink", "tile_eager", "tile_until", "tile_pass2", "tile_pass2_spent",
    // the ink of our own Notes: nib, stroke mask, the tail ahead of the pen
    "#NIB_MAX", "#NIB_STRIDE", "#NIB_SUB", "#NIB_Q", "#PRED_MAX", "#PRED_REC", "struct pred_px", "nib_bits", "nib_built", "nib_cov", "nib_rint", "nib_cov_built",
    "ink_mask", "mask_l", "cfg_mask_first", "cfg_predict_ms", "pred_on", "pred_cov", "pred_rec", "pred_draws", "pv_x4", "plot_seg_calls",
];
/// Newer than some engine worth testing again: another version (EPD_ENGINE_C) may lack them, ours may not.
const NEWER: &[&str] = &["plot_bw", "pe_fast", "pe_lost_x", "pen_ev_at", "cfg_pen_idle_full", "pe_q", "pe_white_send", "pen_idle_full_tick"];
/// The functions under test.
const FUNCS: &[&str] = &[
    "tile_mark_box", "tile_mark", "bw_put", "bw_back", "plot_ioctl", "plot_flush", "pen_eager_ok", "pen_eager_note", "pen_eager_live",
    "pen_eager_frame", "pen_eager_look", "pen_tick", "pe_white_send", "pen_idle_full_tick",
    "mask_ready", "stroke_box_add", "nib_build", "nib_q_for", "nib_cov_build", "plot_segment", "plot_segment_sub", "pred_reset", "pred_sample", "pred_retract", "pred_draw",
    "plot_stamp", "ink_mask_clear",
];

fn word(line: &str, name: &str) -> bool {
    let id = |c: char| c.is_alphanumeric() || c == '_';
    line.match_indices(name).any(|(i, _)| !line[..i].ends_with(id) && !line[i + name.len()..].starts_with(id))
}

fn var(lines: &[&str], name: &str) -> Option<usize> {
    if let Some(d) = name.strip_prefix('#') { return lines.iter().position(|l| l.strip_prefix("#define ").is_some_and(|r| r.starts_with(d) && !r[d.len()..].starts_with(|c: char| c.is_alphanumeric() || c == '_'))); }
    if name.starts_with("struct ") { return lines.iter().position(|l| l.starts_with(&format!("{name} {{"))); }
    lines.iter().position(|l| {
        let code = l.split("/*").next().unwrap();
        l.starts_with("static ") && code.contains(';') && word(code, name) && !code.contains(&format!("{name}(")) && !code.split(['=', ';']).next().unwrap().contains(") {")
    })
}

fn func(lines: &[&str], name: &str) -> Option<(usize, usize)> {
    let a = lines.iter().position(|l| l.starts_with("static ") && l.contains(&format!(" {name}(")) && l.split(&format!(" {name}(")).next().unwrap().find('(').is_none() && l.contains('{'))?;
    if lines[a].matches('{').count() == lines[a].matches('}').count() {
        return Some((a, a));
    }
    Some((a, a + lines[a..].iter().position(|l| *l == "}")?))
}

fn main() {
    let here = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let clean = here.join("../epdbridge/cleanbuild").canonicalize().expect("tools/epdbridge/cleanbuild");
    let src = env::var("EPD_ENGINE_C").map(PathBuf::from).unwrap_or(clean.join("epdbridge.c"));
    let out = PathBuf::from(env::var("OUT_DIR").unwrap());
    println!("cargo:rerun-if-env-changed=EPD_ENGINE_C");
    for f in [src.clone(), here.join("csrc/shim.c"), clean.join("pen_eager.h"), clean.join("panel_geom.h")] {
        println!("cargo:rerun-if-changed={}", f.display());
    }
    let bytes = fs::read(&src).unwrap_or_else(|e| panic!("{}: {e}", src.display()));
    let text = String::from_utf8_lossy(&bytes);
    let lines: Vec<&str> = text.lines().collect();
    let other = env::var_os("EPD_ENGINE_C").is_some();
    let gone = |what: &str| -> ! {
        panic!("{what} is not in {} any more. Was it renamed? Then change VARS or FUNCS in tools/epd-sim/build.rs.", src.display())
    };
    let (mut state, mut code, mut seen) = (String::new(), String::new(), HashSet::new());
    for v in VARS {
        let n = match var(&lines, v) { Some(n) => n, None if other && NEWER.contains(v) => { state += &format!("#define NO_{v} 1\n"); continue } None => gone(v) };
        if seen.insert(n) {
            state += &format!("#line {} \"{}\"\n{}\n", n + 1, src.display(), lines[n]);
        }
    }
    let mut protos = String::new();
    for f in FUNCS {
        let (a, b) = match func(&lines, f) { Some(r) => r, None if other && NEWER.contains(f) => { state += &format!("#define NO_{f} 1\n"); continue } None => gone(f) };
        protos += &format!("{};\n", lines[a].split('{').next().unwrap().trim_end());
        code += &format!("#line {} \"{}\"\n{}\n", a + 1, src.display(), lines[a..=b].join("\n"));
    }
    fs::write(out.join("engine_state.inc"), state).unwrap();
    fs::write(out.join("engine_code.inc"), protos + &code).unwrap();

    let (obj, lib) = (out.join("engine.o"), out.join("libepdengine.a"));
    let _ = fs::remove_file(&lib);
    let run = |c: &mut Command| assert!(c.status().expect("a C compiler (cc) is needed").success(), "the engine's functions did not compile; the errors name lines of epdbridge.c");
    run(Command::new(env::var("CC").unwrap_or("cc".into())).args(["-std=gnu11", "-O2", "-g", "-w", "-Werror=implicit-function-declaration", "-c"])
        .arg("-I").arg(&out).arg("-I").arg(src.parent().unwrap()).arg("-I").arg(&clean).arg(here.join("csrc/shim.c")).arg("-o").arg(&obj));
    run(Command::new("ar").arg("crs").arg(&lib).arg(&obj));
    println!("cargo:rustc-link-search=native={}", out.display());
    println!("cargo:rustc-link-lib=static=epdengine");
    println!("cargo:rustc-env=EPD_ENGINE_SRC={}", src.display());
}

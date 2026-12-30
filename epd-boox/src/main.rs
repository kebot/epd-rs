// SPDX-License-Identifier: AGPL-3.0-only
//! epdhw: the panel by hand, on the tablet. JSON on stdout; exit 0 done, 1 failed, 2 not understood.
const HELP: &str = "epdhw status                               frames driven so far, and whether the panel is at rest
epdhw look                                 the picture on the screen: size of the page, share of ink. Changes nothing
epdhw send X Y W H WAVE [--full] --go      one update of a box (panel pixels) and what the panel did
epdhw square X Y SIZE SHADE WAVE --go      paint a square, send it, measure, put the picture back, measure
WAVE: fast, quality, fastest. SHADE: 0 black to 255 white. Without --go nothing is sent, it is only checked.
send and square are refused while the display engine runs.";

#[cfg(not(target_os = "linux"))]
fn main() { eprintln!("epdhw runs on the tablet: cargo build --release --target aarch64-unknown-linux-musl\n\n{HELP}"); std::process::exit(2) }

#[cfg(target_os = "linux")]
fn main() {
    use epd_boox::{measure, tablet::{self, Tablet}, Display};
    use epd_engine::{Mode, Rect, Request, Wave, H, W};
    use serde_json::{json, Value};
    fn help() -> ! { eprintln!("{HELP}"); std::process::exit(2) }
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let mut flag = |name: &str| { let n = args.len(); args.retain(|a| a != name); args.len() < n };
    let (go, full) = (flag("--go"), flag("--full"));
    let num = |s: &str| s.parse::<u32>().unwrap_or_else(|_| help());
    let wave = |s: &str| match s { "fast" => Wave::Fast, "quality" => Wave::Quality, "fastest" => Wave::Fastest, _ => help() };
    let checked = |r: Request| { if r.at.clip().is_none() { eprintln!("epdhw: {}", epd_boox::Error::OutsidePanel(r.at)); std::process::exit(2) } r };
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    let run = || -> epd_boox::Result<Value> {
        Ok(match words[..] {
            ["status"] if !full => json!(tablet::status()?),
            ["look"] if !full => {
                let (mut t, mut ink) = (Tablet::look()?, 0u64);
                let start = t.now();
                t.picture(&mut |p| for y in 0..H { for x in 0..W { ink += (p.luma(x, y) < 0x90) as u64; } })?;
                json!({ "width": W, "height": H, "ink_percent": ink as f64 * 100.0 / (W as f64 * H as f64), "took_ms": (t.now() - start) * 1000.0 })
            }
            ["send", x, y, w, h, v] => {
                let r = checked(Request { at: Rect { x: num(x), y: num(y), w: num(w), h: num(h) }, wave: wave(v), mode: if full { Mode::Full } else { Mode::Changed } });
                if go { json!(measure::measure(&mut Tablet::drive()?, r)?) } else { json!({ "would_send": r }) }
            }
            ["square", x, y, size, shade, v] if !full => {
                let (size, shade) = (num(size), num(shade).try_into().unwrap_or_else(|_| help()));
                let r = checked(Request { at: Rect { x: num(x), y: num(y), w: size, h: size }, wave: wave(v), mode: Mode::Changed });
                if go { let [shown, back] = measure::square(&mut Tablet::drive()?, r, shade)?; json!({ "shown": shown, "put_back": back }) } else { json!({ "would_send": r, "shade": shade }) }
            }
            _ => help(),
        })
    };
    match run() {
        Ok(v) => println!("{v}"),
        Err(e) => { eprintln!("epdhw: {e}"); std::process::exit(1) }
    }
}

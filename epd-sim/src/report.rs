// SPDX-License-Identifier: AGPL-3.0-only
//! What a test may ask of a run, and pictures and reasons for when the answer is no.
use crate::world::World;
use crate::panel::{level, Why, H, W};
use crate::scene::{at, to_page, to_panel, App, At, Run, Scene, Stroke, Tool};
use serde::{Deserialize, Serialize};
use std::{fmt::Write as _, fs, path::{Path, PathBuf}};

/// The glass against the app's picture, in pixels.
#[derive(Clone, Debug, Default, Serialize)]
pub struct Glass {
    /// Pixels of ink in the picture: darker than white by 4 levels of 16.
    pub ink: usize,
    /// Ink in the picture that the glass does not show.
    pub missing: usize,
    /// Ink on the glass that the picture no longer has.
    pub leftover: usize,
    /// Any other shade that is not the picture's.
    pub off_shade: usize,
    /// Boxes on the page (left, top, right, bottom) round what is wrong, the worst first.
    pub places: Vec<(usize, usize, usize, usize)>,
}

pub fn glass(w: &World) -> Glass {
    let mut g = Glass::default();
    const T: usize = 64;
    let mut tiles = std::collections::BTreeMap::<(usize, usize), (usize, [usize; 4])>::new();
    for y in 0..H { for x in 0..W {
        let (want, is) = (level(w.luma(x, y)) as i32, w.panel.glass[y * W + x] as i32);
        g.ink += (want <= 11) as usize;
        if want == is { continue; }
        if is - want >= 4 { g.missing += 1 } else if want - is >= 4 { g.leftover += 1 } else { g.off_shade += 1 }
        let weight = if (is - want).abs() >= 4 { 1000 } else { 1 };   // missing and leftover ink first
        let (px, py) = to_page(x, y);
        let e = tiles.entry((py / T, px / T)).or_insert((0, [px, py, px, py]));
        e.0 += weight;
        e.1 = [e.1[0].min(px), e.1[1].min(py), e.1[2].max(px), e.1[3].max(py)];
    } }
    let mut v: Vec<_> = tiles.into_values().collect();
    v.sort_by_key(|a| std::cmp::Reverse(a.0));
    g.places = v.iter().take(8).map(|(_, b)| (b[0], b[1], b[2], b[3])).collect();
    g
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Layer { App, Driver, Glass, Diff }
impl std::str::FromStr for Layer {
    type Err = String;
    fn from_str(s: &str) -> Result<Layer, String> { Ok(match s { "app" => Layer::App, "driver" => Layer::Driver, "glass" => Layer::Glass, "diff" => Layer::Diff, _ => return Err(format!("no layer {s:?}: app, driver, glass or diff")) }) }
}

/// A layer as a PNG, upright; `crop` in page pixels (left, top, width, height), every `step`th pixel, the darkest of each square.
pub fn png(w: &World, layer: Layer, crop: (usize, usize, usize, usize), step: usize) -> Vec<u8> {
    let (l, t, cw, ch) = (crop.0, crop.1, crop.2 / step, crop.3 / step);
    let mut rgb = Vec::with_capacity(cw * ch * 3);
    for y in 0..ch { for x in 0..cw {
        let (mut dark, mut miss, mut left, mut shade) = (15u8, false, false, false);
        for sy in 0..step { for sx in 0..step {
            let p = to_panel((( l + x * step + sx) as i32, (t + y * step + sy) as i32));
            let i = p.1 as usize * W + p.0 as usize;
            let (a, g) = (level(w.luma(p.0 as usize, p.1 as usize)), w.panel.glass[i]);
            dark = dark.min(match layer { Layer::App => a, Layer::Driver => w.panel.believed[i], _ => g });
            miss |= g >= a + 4; left |= a >= g + 4; shade |= a != g;
        } }
        let v = dark * 17;
        rgb.extend(if layer != Layer::Diff { [v; 3] } else if miss { [220, 30, 30] } else if left { [30, 90, 230] } else if shade { [235, 160, 20] } else { [200 + v / 5; 3] });
    } }
    let mut out = vec![];
    let mut e = png::Encoder::new(&mut out, cw as u32, ch as u32);
    e.set_color(png::ColorType::Rgb); e.set_depth(png::BitDepth::Eight);
    let mut wr = e.write_header().unwrap();
    wr.write_image_data(&rgb).unwrap();
    wr.finish().unwrap();
    out
}
pub const PAGE: (usize, usize, usize, usize) = (0, 0, H, W);

pub fn percentile(v: &[f64], p: f64) -> f64 { if v.is_empty() { return f64::NAN; } let mut v = v.to_vec(); v.sort_by(f64::total_cmp); v[((v.len() as f64 * p) as usize).min(v.len() - 1)] }

/// The numbers of a run.
#[derive(Clone, Debug, Serialize)]
pub struct Summary {
    pub name: String, pub glass: Glass,
    /// Full-mode updates: each flashes the whole panel (reported, not measured).
    pub flashes: usize,
    pub updates: usize,
    /// Pen sample to the update that can show it, ms.
    pub pen_ms_median: Option<f64>, pub pen_ms_p90: Option<f64>, pub pen_ms_max: Option<f64>,
    /// Pen samples no update ever covered.
    pub unsent: usize,
    /// Updates during whose call the app swapped its picture.
    pub swapped: usize, pub pen_events_lost: usize,
    pub counters: std::collections::BTreeMap<&'static str, i64>,
}

impl Run {
    pub fn summary(&self) -> Summary { self.summary_with(self.delays(None)) }
    pub fn summary_with(&self, d: Vec<Option<f64>>) -> Summary {
        let ms: Vec<f64> = d.iter().flatten().map(|s| s * 1000.0).collect();
        let r = |p: f64| (!ms.is_empty()).then(|| (percentile(&ms, p) * 10.0).round() / 10.0);
        Summary { name: self.name.clone(), glass: glass(&self.world), flashes: self.updates().iter().filter(|u| u.full).count(), updates: self.updates().len(), pen_ms_median: r(0.5), pen_ms_p90: r(0.9), pen_ms_max: r(1.0),
            unsent: d.iter().filter(|x| x.is_none()).count(), swapped: self.updates().iter().filter(|u| u.swapped).count(), pen_events_lost: self.world.lost, counters: self.counters.iter().copied().collect() }
    }
    /// The story of one spot on the page, in order.
    pub fn explain(&self, p: At) -> String {
        let (x, y) = { let q = to_panel(p); (q.0 as usize, q.1 as usize) };
        let mut ev: Vec<(f64, String)> = vec![];
        if let Some(s) = self.pen.iter().find(|s| matches!(s.kind, crate::world::Pen::Down | crate::world::Pen::Move) && (s.x - x as i32).abs() < 8 && (s.y - y as i32).abs() < 8) { ev.push((s.t, "the pen passes here".into())); }
        for u in self.updates().iter().filter(|u| u.at.has(x, y)) {
            let why = match u.why { Why::Pen => "the pen is or was near", Why::White => "the pen is away: strokes to white first", Why::Greys => "then their greys", Why::Settle => "the page is at rest: quality pass", Why::Live => "the page moves, or keys are typed", Why::Clean => "a clean of the whole panel", Why::Asked => "the app asked for it", Why::Sleep => "the sleep picture", Why::Test => "asked for by the test", Why::Repair => "remove temporary ink" };
            ev.push((u.call, format!("update {} {}{} ({why}): {} pixels changed in its box, {} frames{}", u.n, if u.wave == 2 { "quality" } else { "fast" }, if u.full { ", FULL: flashes" } else { "" }, u.changed, u.frames, if u.swapped { "; the app swapped its picture during the call, so the driver copied the new one unprepared" } else { "" })));
        }
        ev.sort_by(|a, b| a.0.total_cmp(&b.0));
        let i = y * W + x;
        let mut s = ev.iter().fold(String::new(), |mut s, e| { let _ = writeln!(s, "{:>8.1} ms  {}", Run::ms(e.0), e.1); s });
        let _ = writeln!(s, "  at the end  app {}, driver believes {}, glass shows {} (0 black, 15 white)", level(self.world.luma(x, y)), self.world.panel.believed[i], self.world.panel.glass[i]);
        s
    }
    /// Starts a chain of expectations. The first that fails ends the test, says why, and leaves pictures.
    pub fn expect(&self) -> Expect<'_> { Expect { run: self, sum: self.summary() } }
}

pub struct Expect<'a> { run: &'a Run, pub sum: Summary }
impl Expect<'_> {
    #[track_caller]
    fn must(self, ok: bool, what: String) -> Self {
        if ok { return self; }
        let name: String = self.run.name.chars().map(|c| if c.is_alphanumeric() { c } else { '-' }).collect();
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/failed").join(name);
        let mut shown = String::new();
        if fs::create_dir_all(&dir).is_ok() { for (n, l) in [("app", Layer::App), ("glass", Layer::Glass), ("diff", Layer::Diff)] { let f = dir.join(format!("{n}.png")); if fs::write(&f, png(&self.run.world, l, PAGE, 2)).is_ok() { let _ = write!(shown, "\n    {}", f.display()); } } }
        let spot = self.sum.glass.places.first().map(|p| { let q = self.worst_spot(*p); format!("\n  the story of {},{}:\n{}", q.0, q.1, self.run.explain(q)) }).unwrap_or_default();
        panic!("{}: {what}{spot}  pictures:{shown}\n  numbers: {}", self.run.name, serde_json::to_string(&self.sum).unwrap());
    }
    fn worst_spot(&self, b: (usize, usize, usize, usize)) -> At {
        for y in b.1..=b.3 { for x in b.0..=b.2 { let p = to_panel((x as i32, y as i32)); let (a, g) = (level(self.run.world.luma(p.0 as usize, p.1 as usize)), self.run.world.panel.glass[p.1 as usize * W + p.0 as usize]); if a.abs_diff(g) >= 4 || (self.sum.glass.missing + self.sum.glass.leftover == 0 && a != g) { return at(x as i32, y as i32); } } }
        at(b.0 as i32, b.1 as i32)
    }
    /// The glass shows the app's picture, greys included: nothing missing, nothing left over.
    #[track_caller]
    pub fn complete(self) -> Self { let g = self.sum.glass.clone(); self.must(g.missing + g.leftover + g.off_shade == 0, format!("the glass is not the app's picture: {} pixels missing, {} left over, {} in another shade", g.missing, g.leftover, g.off_shade)) }
    #[track_caller]
    pub fn no_ink_missing(self) -> Self { let n = self.sum.glass.missing; self.must(n == 0, format!("{n} pixels of ink are missing on the glass")) }
    /// The other way round, to show that a test can fail.
    #[track_caller]
    pub fn ink_missing(self) -> Self { let n = self.sum.glass.missing; self.must(n > 0, "ink was expected to be missing and none is".into()) }
    #[track_caller]
    pub fn no_flash(self) -> Self { let n = self.sum.flashes; self.must(n == 0, format!("{n} full-mode updates, each flashes the whole panel")) }
    #[track_caller]
    pub fn all_pen_sent(self) -> Self { let n = self.sum.unsent; self.must(n == 0, format!("{n} pen samples were never covered by an update")) }
    #[track_caller]
    pub fn pen_median_under_ms(self, ms: f64) -> Self { let v = self.sum.pen_ms_median; self.must(v.is_some_and(|v| v < ms), format!("pen to update takes {v:?} ms (median), wanted under {ms}")) }
    #[track_caller]
    pub fn pen_p90_under_ms(self, ms: f64) -> Self { let v = self.sum.pen_ms_p90; self.must(v.is_some_and(|v| v < ms), format!("pen to update takes {v:?} ms (slowest tenth), wanted under {ms}")) }
    /// No sample waits longer: a piece that only the pass at rest brings is late, not lost.
    #[track_caller]
    pub fn pen_max_under_ms(self, ms: f64) -> Self { let v = self.sum.pen_ms_max; self.must(v.is_some_and(|v| v < ms), format!("the slowest pen sample took {v:?} ms, wanted under {ms}")) }
    #[track_caller]
    pub fn updates_at_most(self, n: usize) -> Self { let v = self.sum.updates; self.must(v <= n, format!("{v} updates, wanted at most {n}")) }
    #[track_caller]
    pub fn counter(self, name: &str, ok: impl Fn(i64) -> bool) -> Self { let v = self.run.counter(name); self.must(ok(v), format!("counter {name} is {v}")) }
}

/// A scene in a file (TOML), for `epdctl` and for tests without Rust.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SceneFile {
    /// What it guards against.
    pub about: String,
    #[serde(default)] app: Option<String>,
    #[serde(default)] tool: Option<Tool>,
    #[serde(default)] shade: Option<u8>,
    #[serde(default)] delay_ms: Option<f64>,
    #[serde(default)] pressure: Option<Pressure>,
    #[serde(default)] celsius: Option<i32>,
    #[serde(default)] set: std::collections::BTreeMap<String, i32>,
    #[serde(rename = "do")] steps: Vec<Step>,
    #[serde(default)] pub expect: Wanted,
}
#[derive(Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum Pressure { Alternating, Ramp }

#[derive(Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum Step {
    /// Points on the page, and how long the stroke takes.
    Stroke { through: Vec<At>, #[serde(default = "half_second")] ms: u32 },
    Scribble { from: At, to: At },
    Dot { at: At },
    WaitMs(u32),
    AppPaints { from: At, to: At, shade: u8 },
    EngineHeldMs(u32),
}
fn half_second() -> u32 { 500 }
#[derive(Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
pub struct Wanted { complete: Option<bool>, no_flash: Option<bool>, ink_missing: Option<bool>, all_pen_sent: Option<bool>, pen_median_under_ms: Option<f64>, pen_p90_under_ms: Option<f64>, pen_max_under_ms: Option<f64>, updates_at_most: Option<usize> }

impl SceneFile {
    pub fn load(path: &Path) -> Result<(SceneFile, Scene), String> {
        let text = fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let f: SceneFile = toml::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
        let mut app = match f.app.as_deref().unwrap_or("plain") { "plain" => App::plain(), "ink_api" => App::ink_api(), "dark_grey" => App::dark_grey(), "excalidraw" => App::excalidraw(), "notes" => App::notes(), a => return Err(format!("{}: no app {a:?}: plain, ink_api, excalidraw or notes", path.display())) };
        if let Some(v) = f.tool { app.tool = v }
        if let Some(v) = f.shade { app.shade = v }
        if let Some(v) = f.delay_ms { app.delay_ms = v }
        let mut s = Scene::new(app).named(&path.file_stem().unwrap().to_string_lossy());
        s = match f.pressure {
            Some(Pressure::Alternating) => s.pressure(
                |t| if ((t*6.0) as usize).is_multiple_of(2) { 3500 } else { 1000 },
                |p| if p>=2048 { 7 } else { 3 }),
            Some(Pressure::Ramp) => s.pressure(|t| (4096.0*t) as i32, |p| 3+2*(p/1400)),
            None => s,
        };
        if let Some(c) = f.celsius { s = s.celsius(c) }
        for (k, v) in &f.set { s = s.set(k, *v) }
        for d in &f.steps {
            s = match d {
                Step::Stroke { through, .. } if through.is_empty() => return Err(format!("{}: a stroke needs a point", path.display())),
                Step::Stroke { through, ms } => s.pen(Stroke::through(through).over_ms(*ms)),
                Step::Scribble { from, to } => s.pen(Stroke::scribble(*from, *to)),
                Step::Dot { at } => s.pen(Stroke::dot(*at)),
                Step::WaitMs(ms) => s.wait_ms(*ms),
                Step::AppPaints { from, to, shade } => s.app_paints(*from, *to, *shade),
                Step::EngineHeldMs(ms) => s.engine_held_ms(*ms),
            }
        }
        Ok((f, s))
    }
}
impl Wanted {
    /// What was wanted and is not so.
    pub fn failures(&self, s: &Summary) -> Vec<String> {
        let mut v = vec![];
        let mut no = |bad: bool, t: String| if bad { v.push(t) };
        let g = &s.glass;
        no(self.complete == Some(true) && g.missing + g.leftover + g.off_shade > 0, format!("complete: {} pixels missing, {} left over, {} in another shade", g.missing, g.leftover, g.off_shade));
        if let Some(w) = self.ink_missing { no(w != (g.missing > 0), format!("ink_missing = {w}: {} pixels missing", g.missing)); }
        no(self.no_flash == Some(true) && s.flashes > 0, format!("no_flash: {} full-mode updates", s.flashes));
        no(self.all_pen_sent == Some(true) && s.unsent > 0, format!("all_pen_sent: {} samples never sent", s.unsent));
        if let Some(w) = self.pen_median_under_ms { no(s.pen_ms_median.is_none_or(|m| m >= w), format!("pen_median_under_ms = {w}: {:?}", s.pen_ms_median)); }
        if let Some(w) = self.pen_p90_under_ms { no(s.pen_ms_p90.is_none_or(|m| m >= w), format!("pen_p90_under_ms = {w}: {:?}", s.pen_ms_p90)); }
        if let Some(w) = self.pen_max_under_ms { no(s.pen_ms_max.is_none_or(|m| m >= w), format!("pen_max_under_ms = {w}: {:?}", s.pen_ms_max)); }
        if let Some(w) = self.updates_at_most { no(s.updates > w, format!("updates_at_most = {w}: {}", s.updates)); }
        v
    }
}

fn base64(b: &[u8]) -> String {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut s = String::with_capacity(b.len() * 4 / 3 + 4);
    for c in b.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        for k in 0..4 { s.push(if k <= c.len() { A[(n >> (18 - 6 * k)) as usize & 63] as char } else { '=' }) }
    }
    s
}

/// One HTML file to step through a scene: the app's picture, the driver's belief and the glass side by side.
pub fn page(scene: &Scene) -> Result<String, String> {
    let first = scene.run_seen(&[], &mut |_| {})?;
    let end = first.updates().last().map_or(500.0, |u| Run::ms(u.done)) + 60.0;
    // the part of the page where anything happened
    let (mut l, mut t, mut r, mut b) = (H, W, 0, 0);
    for u in first.updates() { let (r0, t0) = to_page(u.at.x, u.at.y); let (l0, b0) = to_page(u.at.x + u.at.w - 1, u.at.y + u.at.h - 1); l = l.min(l0); t = t.min(t0); r = r.max(r0); b = b.max(b0); }
    if r <= l || b <= t { (l, t, r, b) = (0, 0, H - 1, W - 1); }
    let crop = (l, t, r - l + 1, b - t + 1);
    let step = (crop.2.max(crop.3) / 700).max(1);
    let n = 48;
    let stops: Vec<f64> = (0..n).map(|k| end * (k as f64 + 1.0) / n as f64).collect();
    let mut frames = vec![];
    scene.run_seen(&stops, &mut |w| {
        let img = [Layer::App, Layer::Driver, Layer::Glass, Layer::Diff].map(|x| base64(&png(w, x, crop, step)));
        let ink = w.ink_trace().map(|trace| trace.frame(|(x,y)| {
            let (a,b) = to_page(x as usize, y as usize);
            ((a as i32 - l as i32) / step as i32, (b as i32 - t as i32) / step as i32)
        }));
        frames.push(serde_json::json!({ "ms": Run::ms(w.now).round(), "img": img, "ink": ink }))
    })?;
    let ups: Vec<_> = first.updates().iter().map(|u| { let (r0, t0) = to_page(u.at.x, u.at.y); let (l0, b0) = to_page(u.at.x + u.at.w - 1, u.at.y + u.at.h - 1); serde_json::json!({ "n": u.n, "why": u.why, "wave": u.wave, "full": u.full, "ms": Run::ms(u.call), "done": Run::ms(u.done), "changed": u.changed, "frames": u.frames, "swapped": u.swapped, "box": [(l0 - l) / step, (t0 - t) / step, (r0 - l0 + 1) / step, (b0 - t0 + 1) / step] }) }).collect();
    let ink = first.world.ink_trace().map(|trace| trace.report(&first));
    let data = serde_json::json!({ "summary": first.summary(), "ink": ink, "w": crop.2 / step, "h": crop.3 / step, "frames": frames, "updates": ups }).to_string().replace("</", "<\\/");
    Ok(include_str!("viewer.html").replace("/*DATA*/null", &data))
}

pub fn write(path: &PathBuf, bytes: &[u8]) -> Result<(), String> { fs::write(path, bytes).map_err(|e| format!("{}: {e}", path.display())) }

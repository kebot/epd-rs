// SPDX-License-Identifier: AGPL-3.0-only
//! The loop: reads what the system says, hands it to the engine, lets it have its turn, and waits.
use crate::{app_file, conf::Settings, desk::{Desk, News}, feed::Tail, pad, ring::{self, Wish}, tablet::Glass};
use epd_engine::{ask::Ask, engine::{Engine, Front}, host::Host, pen::Pen};
use epd_hal::input::property;
use std::{fs::{self, File, OpenOptions}, os::unix::fs::{FileExt, PermissionsExt}, time::{Duration, SystemTime}};

const DIR: &str = "/data/user_de/0/com.bookedos.epdsettings/files";
const KEYBOARD: &str = "/data/user_de/0/com.bookedos.keyboard/files/shown";
const OVERRIDE: &str = "/data/local/onyx/epd.override";
const TRACE: &str = "/data/local/tmp/epd-sends.log";

/// A small file that is read again only when it has changed.
struct Watched { path: String, seen: Option<(SystemTime, u64)> }
impl Watched {
    fn new(path: impl Into<String>) -> Watched { Watched { path: path.into(), seen: None } }
    fn changed(&mut self) -> bool { let now = fs::metadata(&self.path).ok().and_then(|m| Some((m.modified().ok()?, m.len()))); let new = now != self.seen; self.seen = now; new }
    fn read(&self) -> String { fs::read_to_string(&self.path).unwrap_or_default() }
}

/// The request ring of the app in front.
struct Ring { app: String, file: Option<File>, mark: u32, tried_at: f64 }
impl Ring {
    fn wishes(&mut self, app: &str, t: f64) -> Vec<Wish> {
        if self.app != app { *self = Ring { app: app.into(), file: None, mark: 0, tried_at: f64::MIN }; }
        let mut b = [0; ring::HEADER];
        if self.file.is_none() {
            if t - self.tried_at < 1.0 { return vec![]; }
            self.tried_at = t;
            let Some(f) = app_file(app, "epd_ring").and_then(|p| OpenOptions::new().read(true).write(true).open(p).ok()) else { return vec![] };
            if f.read_exact_at(&mut b, 0).is_err() { return vec![]; }
            let Some((head, mark)) = ring::header(&b) else { return vec![] };
            self.mark = ring::go_on(head, mark);
            self.file = Some(f);
        }
        let f = self.file.as_ref().expect("just opened");
        if f.read_exact_at(&mut b, 0).is_err() { self.file = None; return vec![]; }
        let Some((head, _)) = ring::header(&b) else { self.file = None; return vec![] };
        if head == self.mark { return vec![]; }
        let mut all = vec![0; ring::SIZE];
        if f.read_exact_at(&mut all, 0).is_err() { return vec![]; }
        let w = ring::wishes(&all, head, self.mark);
        self.mark = head;
        let _ = f.write_all_at(&head.to_le_bytes(), ring::MARK_AT);
        w
    }
}

fn wish(e: &mut Engine, app: &str, w: Wish, t: f64) {
    match w {
        Wish::Fast(at) => e.ask_fast(at),
        Wish::Dry(at) => e.ask_dry(at),
        Wish::Greys { at, full, picture } => {
            // read once: a file that stays would be written back to the flash
            let picture = picture.then(|| app_file(app, "epd_page")).flatten().and_then(|p| { let b = fs::read(&p).ok(); let _ = fs::remove_file(&p); ring::picture(&b?, at) });
            e.ask(Ask { at, full, picture, ready: false, gentle: false }, t);
        }
    }
}

fn pad_of(app: &str) -> Option<epd_engine::engine::Pad> {
    let path = app_file(app, "pad_rect")?;
    let old = fs::metadata(&path).ok()?.modified().ok()?.elapsed().unwrap_or(Duration::ZERO);
    if old.as_secs() > pad::STALE_S { return None; }
    pad::pad(&fs::read_to_string(&path).ok()?)
}

/// Lets the app in front write: is the pen over something of ours?
fn busy(p: &Pen) -> bool { p.down || p.near }

/// The numbers the measuring scripts read, under the names the C engine has for them.
fn stats(e: &Engine, g: &Glass, turns: u64) {
    let s = &g.sent;
    let text = format!("engine=rust\npen_resyncs={}\nsyn_dropped={}\npen_eager_strokes={}\npen_eager_frames={}\npen_eager_scrolls={}\npen_eager_aways={}\npen_idle_fulls={}\npen_idle_flips={}\npred_draws={}\nsent_pen={}\nsent_white={}\nsent_greys={}\nsent_settle={}\nsent_live={}\nsent_clean={}\nsent_asked={}\nsent_sleep={}\nrefused={}\nblinks_skipped={}\nturns={turns}\n",
        e.pen.found, e.pen.lost, e.follow.strokes, e.follow.pictures, e.follow.scrolls, e.follow.aways, e.redraw.boxes, e.redraw.swaps, e.ink.tails_drawn, s[0], s[1], s[2], s[3], s[4], s[5], s[6], s[7], g.refused, e.refresh.blinks());
    let (new, path) = (format!("{DIR}/pen_stats.tmp"), format!("{DIR}/pen_stats"));
    if fs::write(&new, text).is_ok() { let _ = fs::set_permissions(&new, fs::Permissions::from_mode(0o644)); let _ = fs::rename(&new, &path); }
}

/// Runs until `beat` says that nobody listens any more.
pub fn run(mut beat: impl FnMut() -> bool) -> Result<(), String> {
    let mut g = Glass::new().map_err(|e| e.to_string())?;
    let read = || Settings::read([fs::read_to_string(format!("{DIR}/epd.conf")).unwrap_or_default().as_str(), fs::read_to_string(OVERRIDE).unwrap_or_default().as_str()]);
    let mut e = Engine::new(read().engine, g.digitizer());
    let keys_from = g.touch_length() * 45 / 100;
    let (mut desk, mut feed, mut front) = (Desk::default(), Tail::default(), Front::default());
    let (mut conf, mut over, mut state, mut keyboard) = (Watched::new(format!("{DIR}/epd.conf")), Watched::new(OVERRIDE), Watched::new(format!("{DIR}/state")), Watched::new(KEYBOARD));
    let mut ring = Ring { app: String::new(), file: None, mark: 0, tried_at: 0.0 };
    let events = format!("{DIR}/events");
    let (mut looked, mut second, mut inside_at, mut active_at, mut keys_shown, mut down_at, mut turns, mut stats_at) = (f64::MIN, f64::MIN, 0.0, g.now(), false, 0.0, 0u64, 0.0);
    g.new_picture();
    e.start(&mut g);
    e.refresh.ask_clean();   // whatever the program before us left on the glass
    crate::say!("epdbridge: the Rust display engine runs");
    loop {
        turns += 1;
        let t = g.now();
        if t - second >= 1.0 { second = t; if !beat() { return Ok(()); } }

        // what the system says
        if let Ok(len) = fs::metadata(&events).map(|m| m.len()) {
            if let Some(from) = feed.from(len) {
                let mut new = vec![0; (len - from) as usize];
                if File::open(&events).and_then(|f| f.read_exact_at(&mut new, from)).is_ok() {
                    for ev in feed.add(&new) {
                        active_at = t;
                        match desk.event(ev) { Some(News::Panel) => e.refresh.ask_show(t), Some(News::PanelGone) => e.refresh.ask_clean(), None => {} }
                    }
                }
            }
        }
        match property(c"debug.tracing.screen_state").as_str() { "2" => e.screen.set(true, t), "1" | "3" | "4" => e.screen.set(false, t), _ => {} }
        let awake = e.screen.on();
        if t - looked >= 0.1 {
            looked = t;
            if conf.changed() | over.changed() {
                let s = read();
                (e.config, e.refresh.clean_every, g.sleep_picture) = (s.engine, s.clean_every, s.sleep_picture);
                if s.trace != g.trace.is_some() { g.trace = s.trace.then(|| OpenOptions::new().append(true).create(true).open(TRACE).ok()).flatten(); }
            }
            if state.changed() { desk.state(&state.read()); }
            if keyboard.changed() { keys_shown = keyboard.read().starts_with('1'); }
            if awake { desk.pad = pad_of(&desk.app); }
        }
        if e.touch.down_at > down_at { down_at = e.touch.down_at; active_at = t; if keys_shown && e.touch.at().0 >= keys_from { desk.key_at = Some(t); } }
        if e.touch.moved { desk.key_at = None; }
        let f = desk.front(t);
        if f != front { if f.app != front.app { active_at = t; } front = f; e.front(front.clone()); }
        if awake { for w in ring.wishes(&desk.app, t) { active_at = t; wish(&mut e, &desk.app, w, t); } }

        // has the picture changed?
        let mut new = g.new_picture();
        if new { active_at = t; }
        if awake && desk.silent() && t - inside_at >= if t - active_at < 6.0 { 0.25 } else { 1.0 } { inside_at = t; new |= g.changed_inside(); }

        let before = g.now();
        if new { g.note('R', before, format_args!("new")); }
        e.pass(&mut g, new);
        if g.trace.is_some() && g.now() - before > 0.003 { g.note('P', before, format_args!("pass")); }

        if awake && t - stats_at >= 3.0 { stats_at = t; stats(&e, &g, turns); }
        if busy(&e.pen) || e.touch.down { active_at = t; }
        // Android turns through three buffers: a wait longer than two pictures would miss some
        let pause = if !e.screen.on() { if matches!(e.screen, epd_engine::asleep::Screen::Off { .. }) { 0.12 } else { 0.012 } } else if e.pen.down { 0.004 } else if t - active_at < 2.0 || !e.refresh.drawn() { 0.012 } else { 0.04 };
        g.wait(pause);
    }
}

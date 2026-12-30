// SPDX-License-Identifier: AGPL-3.0-only
//! The loop: reads what the system says, hands it to the engine, lets it have its turn, and waits.
use crate::{app_file, pace::Pace, files::{events_path, new_lines, put, state_path, ConfFiles, Watched, DIR}, conf::Settings, desk::{Desk, News}, window::screen_on, feed::{event, Tail}, pad, ring::{self, Wish}, tablet::Glass};
use epd_engine::{ask::Ask, engine::{Engine, Front}, host::{Host, Why}, pen::Pen};
use epd_linux::property;
use std::{fs::{self, File, OpenOptions}, os::unix::fs::FileExt, time::Duration};

const KEYBOARD: &str = "/data/user_de/0/com.bookedos.keyboard/files/shown";
const TRACE: &str = "/data/local/tmp/epd-sends.log";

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
        let w = ring::wishes(&all, head, ring::read_on(head, self.mark));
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

/// Is the pen down or near? The loop stays quick while it is.
fn busy(p: &Pen) -> bool { p.down || p.near }

/// The numbers the measuring scripts read.
fn stats(e: &Engine, g: &Glass, turns: u64, mode: epd_engine::engine::TrialMode) {
    let mut text = format!("engine=rust\nadaptive_mode={mode:?}\n");
    text += &format!("adaptive_sends={}\n", e.reconstructed());
    for (k, v) in e.counters() { text += &format!("{k}={v}\n"); }
    for why in Why::ALL { text += &format!("sent_{}={}\n", why.name(), g.sent[why as usize]); }
    text += &format!("refused={}\nturns={turns}\n", g.refused);
    put(&format!("{DIR}/pen_stats"), &text);
}

/// Runs until `beat` says that nobody listens any more.
pub fn run(mut beat: impl FnMut() -> bool) -> Result<(), String> {
    let mut g = Glass::new().map_err(|e| e.to_string())?;
    let mut conf = ConfFiles::new();   // changed on the first turn: the rest of the settings are taken there
    let read = |c: &ConfFiles| { let (main, over) = c.read(); Settings::read([main.as_str(), over.as_str()]) };
    let mut e = Engine::new(read(&conf).engine, g.digitizer());
    let (mut desk, mut feed, mut front) = (Desk::default(), Tail::default(), Front::default());
    let (mut state, mut keyboard) = (Watched::new(state_path()), Watched::new(KEYBOARD));
    let mut ring = Ring { app: String::new(), file: None, mark: 0, tried_at: 0.0 };
    let events = events_path();
    let mut pace = Pace::new(g.now(), g.touch_length());
    let (mut looked, mut second, mut turns, mut stats_at) = (f64::MIN, f64::MIN, 0u64, 0.0);
    g.new_picture();
    e.start(&mut g);
    e.ask_clean();   // whatever the program before us left on the glass
    let mut trial = String::new();
    crate::say!("epdbridge: the Rust display engine runs");
    loop {
        turns += 1;
        let t = g.now();
        if t - second >= 1.0 { second = t; if !beat() { return Ok(()); } }

        // what the system says
        for ev in new_lines(&mut feed, &events).unwrap_or_default().iter().filter_map(|l| event(l)) {
            pace.active(t);
            match desk.event(ev) { Some(News::Panel) => e.ask_show(t), Some(News::PanelGone) => e.ask_clean(), None => {} }
        }
        if let Some(on) = screen_on(&property(c"debug.tracing.screen_state")) { e.display(on, t); }
        let awake = e.display_on();
        if t - looked >= 0.1 {
            looked = t;
            trial = property(c"debug.epd.adaptive_ink");
            if conf.changed() {
                let s = read(&conf);
                e.configure(s.engine, s.clean_every);
                g.sleep_picture = s.sleep_picture;
                if s.trace != g.trace.is_some() { g.trace = s.trace.then(|| OpenOptions::new().append(true).create(true).open(TRACE).ok()).flatten(); }
            }
            if state.changed() { desk.state(&state.read()); }
            if keyboard.changed() { pace.keys_shown = keyboard.read().starts_with('1'); }
            if awake { desk.pad = pad_of(&desk.app); }
        }
        if pace.touched(t, e.touch().down_at, e.touch().at().0) { desk.key_at = Some(t); }
        if e.touch().moved { desk.key_at = None; }
        let f = desk.front(t);
        if f != front { if f.app != front.app { pace.active(t); } front = f; e.front(front.clone()); }
        let mode = crate::desk::ink_mode(&trial, &front, awake);
        e.adaptive_trial(mode);
        if awake { for w in ring.wishes(&desk.app, t) { pace.active(t); wish(&mut e, &desk.app, w, t); } }

        // has the picture changed?
        let mut new = g.new_picture();
        if new { pace.active(t); }
        if awake && desk.silent() && pace.look_inside(t) { new |= g.changed_inside(); }

        let before = g.now();
        if new { g.note('R', before, format_args!("new")); }
        e.pass(&mut g, new);
        if g.trace.is_some() && g.now() - before > 0.003 { g.note('P', before, format_args!("pass")); }

        if awake && t - stats_at >= 3.0 { stats_at = t; stats(&e, &g, turns, mode); }
        if busy(e.pen()) || e.touch().down { pace.active(t); }
        g.wait(e.pause(pace.quiet(t)));
    }
}

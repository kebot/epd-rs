// SPDX-License-Identifier: AGPL-3.0-only
//! Starts the engine and the helper, starts them again, and falls back to the C engine.
use std::{fs::OpenOptions, io::{Read, Write}, os::unix::process::CommandExt, path::Path, process::{Child, Command, Stdio}, sync::{atomic::{AtomicU32, Ordering}, Arc}, thread::{self, sleep}, time::{Duration, Instant}};

/// The first is for trying an engine from memory.
const C_ENGINE: [&str; 2] = ["/dev/epdt/epdbridge-c", "/system/bin/epdbridge-c"];
/// The engine says every second that it is alive; after this long without a word it hangs.
const SILENT: Duration = Duration::from_secs(10);
/// Three failures within this are too many.
const TOO_SOON: Duration = Duration::from_secs(60);
/// Before another try: a program that was just stopped can hold the panel a moment longer.
const PAUSE: Duration = Duration::from_secs(1);

/// init leaves this program without a log of its own.
fn say(what: &str) { if let Ok(mut f) = OpenOptions::new().write(true).open("/dev/kmsg") { let _ = f.write_all(format!("epdbridge: {what}\n").as_bytes()); } }
fn log() -> Stdio { OpenOptions::new().write(true).open("/dev/kmsg").map_or_else(|_| Stdio::inherit(), Stdio::from) }
fn c(path: &str) -> Command { let mut c = Command::new(path); c.args(["--device", "go103", "--panel-only"]).stderr(log()); c }
fn stop(c: &mut Child) { let _ = c.kill(); let _ = c.wait(); }

/// Runs the engine to its end, and says how that came.
fn engine(meanwhile: &mut dyn FnMut()) -> String {
    let run = || Command::new(std::env::current_exe()?).arg("--display").stdout(Stdio::piped()).stderr(log()).spawn();
    let mut child = match run() { Ok(c) => c, Err(e) => return format!("could not start: {e}") };
    let beats = Arc::new(AtomicU32::new(0));
    let (count, mut out) = (beats.clone(), child.stdout.take().expect("piped"));
    thread::spawn(move || { let mut b = [0; 16]; while matches!(out.read(&mut b), Ok(1..)) { count.fetch_add(1, Ordering::Relaxed); } });
    let (mut last, mut at) = (0, Instant::now());
    loop {
        sleep(Duration::from_millis(500));
        meanwhile();
        if let Ok(Some(s)) = child.try_wait() { return format!("ended ({s})"); }
        let n = beats.load(Ordering::Relaxed);
        if n != last { (last, at) = (n, Instant::now()); }
        if at.elapsed() > SILENT { stop(&mut child); return "hung".into(); }
    }
}

#[derive(Default)]
struct Helper { path: Option<&'static str>, child: Option<Child>, started: Option<Instant> }
impl Helper {
    fn keep(&mut self) {
        let Some(path) = self.path else { return };
        if self.child.as_mut().is_some_and(|h| matches!(h.try_wait(), Ok(None))) || self.started.is_some_and(|s| s.elapsed() < Duration::from_secs(10)) { return; }
        self.started = Some(Instant::now());
        self.child = c(path).arg("--helper").spawn().map_err(|e| say(&format!("the helper did not start: {e}"))).ok();
    }
}

/// Only comes back if there is nothing left to run.
pub fn run() -> String {
    let mut helper = Helper { path: C_ENGINE.into_iter().find(|p| Path::new(p).exists()), ..Helper::default() };
    helper.keep();
    let mut failed: Vec<Instant> = vec![];
    loop {
        let why = engine(&mut || helper.keep());
        say(&format!("the Rust display engine {why}"));
        failed.retain(|f| f.elapsed() < TOO_SOON);
        failed.push(Instant::now());
        if failed.len() >= 3 { break; }
        sleep(PAUSE);
    }
    if let Some(h) = &mut helper.child { stop(h); }
    let Some(path) = helper.path else { return "no C engine to fall back on".into() };
    say("the C engine takes over");
    format!("it did not start: {}", c(path).arg0("epdbridge").exec())
}

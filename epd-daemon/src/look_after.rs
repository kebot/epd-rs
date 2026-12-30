// SPDX-License-Identifier: AGPL-3.0-only
//! Starts the engine and the helper, and starts them again. An engine that keeps failing is given a longer rest between tries.
use epd_daemon::restart::{Failures, REST};
use std::{fs::OpenOptions, io::{Read, Write}, process::{Child, Command, Stdio}, sync::{atomic::{AtomicU32, Ordering}, Arc}, thread::{self, sleep}, time::{Duration, Instant}};

/// The engine says every second that it is alive; after this long without a word it hangs.
const SILENT: Duration = Duration::from_secs(10);

/// init leaves this program without a log of its own.
fn say(what: &str) { if let Ok(mut f) = OpenOptions::new().write(true).open("/dev/kmsg") { let _ = f.write_all(format!("epdbridge: {what}\n").as_bytes()); } }
fn log() -> Stdio { OpenOptions::new().write(true).open("/dev/kmsg").map_or_else(|_| Stdio::inherit(), Stdio::from) }
fn stop(c: &mut Child) { let _ = c.kill(); let _ = c.wait(); }

/// The path init started this program by: it still leads to the file after the file was replaced (tried from memory), where
/// /proc/self/exe leads to the deleted one.
fn this_program() -> std::io::Result<std::path::PathBuf> {
    match std::env::args_os().next().map(std::path::PathBuf::from) { Some(p) if p.is_absolute() => Ok(p), _ => std::env::current_exe() }
}

/// Runs the engine to its end, and says how that came.
fn engine(meanwhile: &mut dyn FnMut()) -> String {
    let run = || Command::new(this_program()?).arg("--display").stdout(Stdio::piped()).stderr(log()).spawn();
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

/// The helper: this program with `--helper`. Ended, it is started again, at most every 10 s.
#[derive(Default)]
struct Helper { child: Option<Child>, started: Option<Instant> }
impl Helper {
    fn keep(&mut self) {
        if self.child.as_mut().is_some_and(|h| matches!(h.try_wait(), Ok(None))) || self.started.is_some_and(|s| s.elapsed() < Duration::from_secs(10)) { return; }
        self.started = Some(Instant::now());
        let run = || Command::new(this_program()?).arg("--helper").stdin(Stdio::null()).stdout(Stdio::null()).stderr(log()).spawn();
        self.child = run().map_err(|e| say(&format!("the helper did not start: {e}"))).ok();
    }
}

/// Never ends: the helper keeps running while the engine rests.
pub fn run() -> ! {
    let mut helper = Helper::default();
    helper.keep();
    let mut failures = Failures::default();
    loop {
        let why = engine(&mut || helper.keep());
        say(&format!("the display engine {why}"));
        let rest = failures.failed(Instant::now());
        if rest == REST { say(&format!("three failures within a minute: the next try in {} s", REST.as_secs())); }
        let until = Instant::now() + rest;
        while Instant::now() < until { helper.keep(); sleep(Duration::from_millis(500)); }
    }
}

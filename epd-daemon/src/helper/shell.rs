// SPDX-License-Identifier: AGPL-3.0-only
//! The helper on the tablet: reads the files, the screen's property and Android's tools, hands them to `Helper`, and does what it
//! decides. Android's tools can take seconds, so they run on threads of their own; the loop only ever reads small files.
use super::{android, stock::{Conf, Preinstalled}, Cmd, Do, Helper, Touch};
use crate::{feed::Tail, window::screen_on, files::{events_path, new_lines, put, state_path, ConfFiles, Watched, DIR}};
use epd_linux::property;
use std::{fs, os::unix::process::parent_id, path::Path, process::{Command, Stdio},
          sync::{atomic::{AtomicBool, Ordering}, mpsc, Arc}, thread::{self, sleep}, time::{Duration, Instant}};

/// The owner's way to leave our accessibility service off.
const STOP: &str = "/data/local/tmp/helper.stop";
const TOUCH_IRQ: &str = "/sys/bus/i2c/devices/2-0024/drv_irq";
const LIGHT: [&str; 2] = ["/sys/class/backlight/onyx_bl_br/brightness", "/sys/class/backlight/onyx_bl_ct/brightness"];
/// Longer than this, an Android tool is stopped.
const TIMEOUT: &str = "6";

/// What the threads found out.
enum Heard { Front(android::Front, f64), Services(String), Night(bool) }

/// An Android tool's output, or nothing if it could not run.
fn output(words: &[&str]) -> Option<String> {
    let o = Command::new("/system/bin/timeout").arg(TIMEOUT).args(words).stdin(Stdio::null()).stderr(Stdio::null()).output().ok()?;
    Some(String::from_utf8_lossy(&o.stdout).into_owned())
}
fn exec(c: &Cmd) -> bool {
    let ok = Command::new("/system/bin/timeout").arg(TIMEOUT).args(c).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok_and(|s| s.success());
    say!("epdbridge: helper: {} ({})", c.join(" "), if ok { "done" } else { "failed" });
    ok
}

/// One thing at a time on a thread of its own; a second ask while it runs is the same ask.
fn once(busy: &Arc<AtomicBool>, job: impl FnOnce() + Send + 'static) {
    if busy.swap(true, Ordering::AcqRel) { return; }
    let b = busy.clone();
    thread::spawn(move || { job(); b.store(false, Ordering::Release); });
}

fn status_bar() {
    let dump = |what| output(&["/system/bin/dumpsys", "activity", "service", "com.android.systemui/.SystemUIService", what]).unwrap_or_default();
    put(&format!("{DIR}/statusbar"), &android::status_bar(&dump("StatusBarIconControllerImpl"), &dump("ZenModeControllerImpl"), &dump("QSTileHost")));
}

fn close_all() {
    let tasks = android::recents(&output(&["/system/bin/dumpsys", "activity", "recents"]).unwrap_or_default());
    // home first, the removals out of sight; one made while the switcher is still on its way home fails, so each is tried twice
    exec(&["/system/bin/input", "keyevent", "3"].map(String::from).to_vec());
    sleep(Duration::from_millis(700));
    for id in &tasks {
        let c: Cmd = ["/system/bin/cmd", "activity", "stack", "remove", &id.to_string()].map(String::from).to_vec();
        if !exec(&c) { sleep(Duration::from_millis(300)); exec(&c); }
    }
    say!("epdbridge: helper: close all: home, then {} tasks", tasks.len());
}

/// Sets the kernel's sleep state to on, which wakes the touch chip.
fn wake_touch(why: &str) {
    if fs::write("/sys/power/state", "on").is_ok() { say!("epdbridge: helper: touch: kernel sleep state set to on ({why})"); }
}
fn light(path: &str) -> i32 { fs::read_to_string(path).ok().and_then(|s| s.trim().parse().ok()).unwrap_or(-1) }

/// Runs until the program that started it ends.
pub fn run() {
    let start = Instant::now();
    let now = move || start.elapsed().as_secs_f64();
    let parent = parent_id();
    let mut h = Helper::new(now());

    // commands in the order they were asked for: two quick taps on the rotation never race
    let (todo, jobs) = mpsc::channel::<Vec<Cmd>>();
    thread::spawn(move || for list in jobs { for c in &list { exec(c); } });
    let (status_busy, close_busy) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(false)));

    let (tell, heard) = mpsc::channel::<Heard>();
    let (want_front, want_services) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(false)));
    { let tell = tell.clone();
      thread::spawn(move || if let Some(n) = output(&["/system/bin/dumpsys", "uimode"]).as_deref().and_then(android::night) { let _ = tell.send(Heard::Night(n)); }); }
    { let (wf, ws) = (want_front.clone(), want_services.clone());
      thread::spawn(move || loop {
          if wf.load(Ordering::Acquire) {
              let at = now();
              if let Some(d) = output(&["/system/bin/dumpsys", "window"]) { if tell.send(Heard::Front(android::window_dump(&d), at)).is_err() { return; } }
          }
          if ws.swap(false, Ordering::AcqRel) {
              if let Some(a) = output(&["/system/bin/cmd", "settings", "get", "secure", "enabled_accessibility_services"]) { if tell.send(Heard::Services(a)).is_err() { return; } }
          }
          sleep(Duration::from_millis(700));
      }); }

    let act = |d: Vec<Do>| for d in d { match d {
        Do::Run(c) => { let _ = todo.send(c); }
        Do::StatusBar => once(&status_busy, status_bar),
        Do::CloseAll => once(&close_busy, close_all),
    } };

    let (mut conf, mut list) = (ConfFiles::new(), Watched::new(format!("{DIR}/stock_system.list")));
    let (events, state) = (events_path(), state_path());
    let (mut feed, mut opened, mut written, mut slow) = (Tail::default(), false, None::<String>, f64::MIN);
    say!("epdbridge: helper: runs");
    while parent_id() == parent {
        let t = now();
        if conf.changed() { let (main, over) = conf.read(); h.conf(Conf::read(&main, &over)); }
        if list.changed() { h.list(list.read_some().map(|l| Preinstalled::read(&l))); }
        if let Some(on) = screen_on(&property(c"debug.tracing.screen_state")) { h.screen(on); }
        match h.touch(t) {
            Touch::Wake => wake_touch("display on"),
            Touch::Look => if fs::read_to_string(TOUCH_IRQ).is_ok_and(|s| android::touch_asleep(&s)) { wake_touch("the touch chip was still off") },
            Touch::Nothing => {}
        }
        if let Some(lines) = new_lines(&mut feed, &events) {
            if !opened { opened = true; act(h.opened()); }
            for l in lines { act(h.event(&l, t)); }
        }
        while let Ok(x) = heard.try_recv() { match x {
            Heard::Front(f, at) => h.window_dump(&f, at),
            Heard::Services(a) => act(h.services(t, &a, Path::new(STOP).exists())),
            Heard::Night(n) => h.night(n),
        } }
        want_front.store(h.wants_window_dump(t), Ordering::Release);
        if h.wants_services(t) { want_services.store(true, Ordering::Release); }
        if t - slow >= 1.0 { slow = t; h.light = (light(LIGHT[0]), light(LIGHT[1])); }
        let s = h.state();
        if written.as_ref() != Some(&s) { put(&state, &s); written = Some(s); }
        sleep(Duration::from_millis(if h.screen_off() { 120 } else { 40 }));
    }
}

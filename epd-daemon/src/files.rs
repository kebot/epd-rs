// SPDX-License-Identifier: AGPL-3.0-only
//! Small files the display and the helper share with E-Ink Settings.
use crate::feed::Tail;
use std::{fs, os::unix::fs::{FileExt, PermissionsExt}, time::SystemTime};

/// E-Ink Settings' own folder: there before the first unlock after a restart.
pub const DIR: &str = "/data/user_de/0/com.bookedos.epdsettings/files";
/// E-Ink Settings' settings.
pub fn conf_path() -> String { format!("{DIR}/epd.conf") }
/// What E-Ink Settings tells, a line each (`feed`).
pub fn events_path() -> String { format!("{DIR}/events") }
/// What the helper knows, written for the display (`desk::Desk::state`).
pub fn state_path() -> String { format!("{DIR}/state") }
/// Where the settings are when E-Ink Settings has written none.
pub const FALLBACK_CONF: &str = "/data/local/onyx/epd.conf";
/// The owner's settings, over E-Ink Settings' epd.conf.
pub const OVERRIDE: &str = "/data/local/onyx/epd.override";

/// A small file that is read again only when it has changed.
pub struct Watched { path: String, seen: Option<(SystemTime, u64)> }
impl Watched {
    pub fn new(path: impl Into<String>) -> Watched { Watched { path: path.into(), seen: None } }
    pub fn changed(&mut self) -> bool { let now = fs::metadata(&self.path).ok().and_then(|m| Some((m.modified().ok()?, m.len()))); let new = now != self.seen; self.seen = now; new }
    pub fn read(&self) -> String { fs::read_to_string(&self.path).unwrap_or_default() }
    pub fn read_some(&self) -> Option<String> { fs::read_to_string(&self.path).ok() }
}

/// The settings files, watched: E-Ink Settings' or the fallback, and the owner's over them. The display and the helper read the same.
pub struct ConfFiles { main: Watched, fallback: Watched, over: Watched }
impl ConfFiles {
    pub fn new() -> ConfFiles { ConfFiles { main: Watched::new(conf_path()), fallback: Watched::new(FALLBACK_CONF), over: Watched::new(OVERRIDE) } }
    /// Has any of them changed since the last time?
    pub fn changed(&mut self) -> bool { self.main.changed() | self.fallback.changed() | self.over.changed() }
    /// The settings' text, and the owner's.
    pub fn read(&self) -> (String, String) { (self.main.read_some().or_else(|| self.fallback.read_some()).unwrap_or_default(), self.over.read()) }
}
impl Default for ConfFiles { fn default() -> ConfFiles { ConfFiles::new() } }

/// The lines added to the events file since the last time; None while there is no file.
pub fn new_lines(tail: &mut Tail, path: &str) -> Option<Vec<String>> {
    let len = fs::metadata(path).ok()?.len();
    let Some(from) = tail.from(len) else { return Some(vec![]) };
    let mut new = vec![0; (len - from) as usize];
    Some(if fs::File::open(path).and_then(|f| f.read_exact_at(&mut new, from)).is_ok() { tail.add(&new) } else { vec![] })
}

/// Written whole or not at all, and readable by the apps: a reader never sees half of it.
pub fn put(path: &str, text: &str) {
    let new = format!("{path}.tmp");
    if fs::write(&new, text).is_ok() { let _ = fs::set_permissions(&new, fs::Permissions::from_mode(0o644)); let _ = fs::rename(&new, path); }
}

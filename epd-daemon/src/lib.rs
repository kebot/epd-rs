// SPDX-License-Identifier: AGPL-3.0-only
//! The Go 10.3's programs: the display engine's loop and the helper. What they decide is plain functions over text and bytes, tested on
//! any computer; the parts that need the tablet are `display`, `tablet`, `files`, `helper::shell` and main.rs.
#![forbid(unsafe_code)]
/// A line for the log, in one piece: the kernel's log takes each write as a line of its own.
#[macro_export]
macro_rules! say { ($($t:tt)*) => {{ use std::io::Write; let _ = std::io::stderr().write_all(format!("{}\n", format_args!($($t)*)).as_bytes()); }} }

pub mod conf;
pub mod desk;
pub mod feed;
pub mod helper;
pub mod pace;
pub mod pad;
pub mod restart;
pub mod ring;
pub mod window;
#[cfg(any(target_os = "linux", target_os = "android"))]
pub mod display;
#[cfg(any(target_os = "linux", target_os = "android"))]
pub mod files;
#[cfg(any(target_os = "linux", target_os = "android"))]
pub mod tablet;

use epd_engine::{Rect, H, W};

/// A box on the screen as it is held (1860 across, 2480 down), turned into the panel's pixels and cut to the panel.
pub fn on_panel(x: u32, y: u32, w: u32, h: u32) -> Option<Rect> {
    if x >= H || y >= W || w == 0 || h == 0 { return None; }
    let (w, h) = (w.min(H - x), h.min(W - y));
    Some(Rect { x: y, y: H - x - w, w: h, h: w })
}
/// Files of an app that it shares with us. None for a name no app can have.
pub fn app_file(app: &str, file: &str) -> Option<String> {
    let ok = app.contains('.') && !app.contains("..") && helper::ask::package(app);
    ok.then(|| format!("/data/user_de/0/{app}/files/{file}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn boxes_turn_with_the_screen() {
        assert_eq!(on_panel(0, 0, 1860, 2480), Some(Rect::ALL));
        assert_eq!(on_panel(0, 0, 10, 20), Some(Rect { x: 0, y: 1850, w: 20, h: 10 }));
        assert_eq!(on_panel(1850, 2470, 500, 500), Some(Rect { x: 2470, y: 0, w: 10, h: 10 }));
        assert_eq!(on_panel(1860, 0, 1, 1), None);
        assert_eq!(on_panel(5, 5, 0, 1), None);
    }
    #[test]
    fn only_names_of_apps() {
        assert!(app_file("com.bookedos.notes", "x").is_some());
        for bad in ["", "android", "../etc", "a..b", "a.b/c", "a.b c"] { assert!(app_file(bad, "x").is_none(), "{bad}"); }
    }
}

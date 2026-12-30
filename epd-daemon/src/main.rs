// SPDX-License-Identifier: AGPL-3.0-only
//! `epdbridge` on the Go 10.3. Started by init, it looks after two programs, both itself:
//!   `--display`: the engine, all that is drawn;
//!   `--helper`: what E-Ink Settings asks for that needs the system's rights, and the `state` file; nothing drawn.
//! An engine that ends or hangs is started again; after three failures within a minute, it rests 30 s first.
#[cfg(not(any(target_os = "linux", target_os = "android")))]
fn main() { eprintln!("epdbridge runs on the tablet; its tests run anywhere"); }

#[cfg(any(target_os = "linux", target_os = "android"))]
fn main() {
    if std::env::args().any(|a| a == "--display") {
        use std::io::{stdout, Write};
        if let Err(e) = epd_daemon::display::run(|| stdout().write_all(b".").and_then(|_| stdout().flush()).is_ok()) {
            epd_daemon::say!("epdbridge: the display engine cannot run: {e}");
            std::process::exit(1);
        }
        return;
    }
    if std::env::args().any(|a| a == "--helper") { epd_daemon::helper::shell::run(); return; }
    look_after::run()
}

#[cfg(any(target_os = "linux", target_os = "android"))]
mod look_after;

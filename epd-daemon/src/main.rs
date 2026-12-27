// SPDX-License-Identifier: AGPL-3.0-only
//! `epdbridge` on the Go 10.3. Started without `--display` it looks after two programs:
//!   itself with `--display`: the engine, all that is drawn;
//!   `epdbridge-c --helper`: the rest of the C engine's jobs, the Quick Panel's tiles and the like, no drawing.
//! If the engine ends or hangs three times within a minute, the whole C engine takes this program's place.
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
    let e = look_after::run();
    epd_daemon::say!("epdbridge: {e}");
    std::process::exit(1);
}

#[cfg(any(target_os = "linux", target_os = "android"))]
mod look_after;

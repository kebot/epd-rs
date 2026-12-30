// SPDX-License-Identifier: AGPL-3.0-only
//! The Go 10.3's display engine: what goes to the E Ink panel, when, and how. No system calls: everything outside is behind
//! `host::Host`, which the tablet's daemon and the simulator (../epd-sim) each have.
#![forbid(unsafe_code)]
pub mod adaptive;
pub mod area;
pub mod ask;
pub mod asleep;
pub mod engine;
pub mod follow;
pub mod host;
pub mod ink;
pub mod panel;
pub mod pen;
pub mod redraw;
pub mod refresh;
pub mod tiles;
pub mod timing;
pub mod touch;
pub mod trail;
mod trial;
pub mod watch;
pub use panel::{Mode, Picture, Rect, Request, Wave, H, W};

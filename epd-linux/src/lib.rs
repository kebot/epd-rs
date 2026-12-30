// SPDX-License-Identifier: AGPL-3.0-only
//! The standard half of the tablet: what any Linux or Android device with a pen and a DRM display has. Nothing here knows the
//! E Ink driver (../epd-boox) or the engine. On other systems only `which` is built, for its tests.
pub mod which;
#[cfg(any(target_os = "linux", target_os = "android"))]
pub mod input;
#[cfg(any(target_os = "linux", target_os = "android"))]
pub mod screen;
#[cfg(any(target_os = "linux", target_os = "android"))]
mod sys;
#[cfg(any(target_os = "linux", target_os = "android"))]
pub use sys::{lock, monotonic, property, wait};

/// A system call that failed, and what it was for.
#[derive(Debug)]
pub struct Error { pub what: &'static str, pub why: std::io::Error }
pub type Result<T> = std::result::Result<T, Error>;
#[cfg(any(target_os = "linux", target_os = "android"))]
pub(crate) fn failed(what: &'static str) -> impl FnOnce(std::io::Error) -> Error { move |why| Error { what, why } }

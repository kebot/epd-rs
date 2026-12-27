// SPDX-License-Identifier: AGPL-3.0-only
//! How long the panel takes, from its own waveform file (400_B207_HC4C01_ED103KC2C6), decoded for all 14 temperature ranges.
use epd_hal::Wave;

/// One panel frame, seconds.
pub const FRAME_S: f64 = 1.0 / 85.0;
/// The panel's temperature is not readable; the battery's stands in, this many degrees too low.
pub const WARMER: i32 = 3;

const FROM: [i32; 14] = [0, 3, 6, 9, 12, 15, 18, 21, 24, 27, 30, 33, 38, 43];
const FAST: [u32; 14] = [53, 45, 39, 34, 29, 25, 21, 18, 16, 14, 13, 12, 11, 10];
const FASTEST: [u32; 14] = [28, 25, 23, 20, 17, 14, 12, 10, 8, 8, 8, 8, 8, 8];
const QUALITY: [u32; 14] = [103, 87, 75, 65, 56, 47, 39, 34, 29, 29, 29, 29, 29, 29];

pub fn frames(wave: Wave, celsius: i32) -> u32 {
    let i = FROM.iter().rposition(|f| celsius >= *f).unwrap_or(0);
    match wave { Wave::Fast => FAST[i], Wave::Fastest => FASTEST[i], Wave::Quality => QUALITY[i] }
}

/// From a send until its last frame has passed for sure: the first frame comes 90 to 120 ms after the call.
pub fn done_after(wave: Wave, battery: i32) -> f64 { 0.10 + frames(wave, battery + WARMER) as f64 * FRAME_S + 0.03 }

// SPDX-License-Identifier: AGPL-3.0-only
//! How long to wait before the display engine is started again. An engine that keeps failing is given a longer rest.
use std::time::{Duration, Instant};

/// Three failures within this are too many.
const TOO_SOON: Duration = Duration::from_secs(60);
/// Before another try: a program that was just stopped can hold the panel a moment longer.
pub const PAUSE: Duration = Duration::from_secs(1);
/// Before another try after too many failures: whatever makes it fail (a wake, an app) may have passed by then.
pub const REST: Duration = Duration::from_secs(30);

/// The engine's recent failures.
#[derive(Default)]
pub struct Failures(Vec<Instant>);
impl Failures {
    /// The engine ended at `now`: how long until the next try.
    pub fn failed(&mut self, now: Instant) -> Duration {
        self.0.retain(|f| now.duration_since(*f) < TOO_SOON);
        self.0.push(now);
        if self.0.len() >= 3 { self.0.clear(); REST } else { PAUSE }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn three_quick_failures_and_a_rest() {
        let (t, s) = (Instant::now(), Duration::from_secs);
        let mut f = Failures::default();
        assert_eq!([f.failed(t), f.failed(t + s(10)), f.failed(t + s(20))], [PAUSE, PAUSE, REST]);
        assert_eq!(f.failed(t + s(21)), PAUSE, "counted again from the rest");
        let mut f = Failures::default();
        assert_eq!([f.failed(t), f.failed(t + s(50)), f.failed(t + s(70))], [PAUSE, PAUSE, PAUSE], "the first is over a minute old");
    }
}

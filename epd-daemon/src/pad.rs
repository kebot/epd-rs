// SPDX-License-Identifier: AGPL-3.0-only
//! `pad_rect`, an app's writing area: left top right bottom [half width, follows pressure [light, firm darkness [white ink]]].
use crate::on_panel;
use epd_engine::{engine::Pad, ink::Brush};

/// The app keeps the file fresh while its page shows; an older one was left behind.
pub const STALE_S: u64 = 30;

pub fn pad(text: &str) -> Option<Pad> {
    let n: Vec<i32> = text.split_ascii_whitespace().map_while(|w| w.parse().ok()).collect();
    let &[l, t, r, b, ..] = n.as_slice() else { return None };
    if r <= l || b <= t { return None; }
    let mut brush = Brush::default();
    if let [_, _, _, _, w, p, ..] = *n { (brush.half_width, brush.follows_pressure) = (w.clamp(1, 12), p != 0); }
    if let [_, _, _, _, _, _, lo, hi, ..] = *n { brush.tone = (lo.clamp(1, 255), hi.clamp(1, 255)); }
    brush.white = n.get(8).is_some_and(|w| *w != 0);
    let (l, t) = (l.max(0) as u32, t.max(0) as u32);
    Some(Pad { area: on_panel(l, t, (r.max(0) as u32).checked_sub(l)?, (b.max(0) as u32).checked_sub(t)?)?, brush })
}

#[cfg(test)]
mod tests {
    use super::*;
    use epd_engine::Rect;
    #[test]
    fn reads_what_there_is() {
        assert_eq!(pad("0 100 1860 2480"), Some(Pad { area: Rect { x: 100, y: 0, w: 2380, h: 1860 }, brush: Brush::default() }));
        assert_eq!(pad("0 0 10 10 40 0 0 300 1").unwrap().brush, Brush { half_width: 12, follows_pressure: false, tone: (1, 255), white: true });
        for bad in ["", "1 2 3", "10 0 5 9", "a b c d", "-9 -9 -1 -1"] { assert_eq!(pad(bad), None, "{bad}"); }
    }
}

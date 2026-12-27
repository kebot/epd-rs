// SPDX-License-Identifier: AGPL-3.0-only
//! Everything on the screen that is not ink. Once the screen is still, one update in all greys over what changed; while a
//! finger scrolls or keys are typed, fast ones in black and white, and the greys after. `Refresh` says what is due, from times
//! alone; `Engine` does it.
use crate::{area::{common, union, Region}, timing::done_after};
use epd_hal::{Rect, Wave, H, W};

/// How an app's changes are shown, chosen by the owner for each app.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Style { #[default] Quality, /** Always at once, in black and white. */ Speed }

/// Still for this long: drawn. Android's lock screen fades, so it gets longer; what an app draws of a stroke comes in bits.
const QUIET_S: f64 = 0.02; const QUIET_LOCK_S: f64 = 0.10; const QUIET_PEN_S: f64 = 0.6;
/// A screen that never rests is drawn this long after its first change all the same.
const AT_LAST_S: f64 = 0.4;
/// After a stroke that holds only once no more of its ink is waited for.
const INK_DONE_S: f64 = 1.5;
/// Typing: a key shows at once, in black and white; one that comes with others, at the latest after this.
const TYPING_S: f64 = 0.3;
/// Between two fast pictures of a moving screen: the pace of the panel's own 13 frames.
const LIVE_S: f64 = 0.115;
/// The scroll's last fast picture stays this long before the greys come; a fling is followed no longer than 3 s.
const AFTER_SCROLL_S: f64 = 0.6; const FLING_S: f64 = 3.0;
/// The shade of a tapped row waits this long for the page it opens, which would have to wait for the panel otherwise.
const ROW_S: f64 = 0.25;

/// The Quick Panel's picture is waited for no longer.
const SHOW_S: f64 = 0.8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Due { Nothing, /** Fast, in black and white: the greys are still owed. */ Live, Settle, /** The whole panel, every pixel driven. */ Clean, /** The Quick Panel, fast. */ Show }

/// What `due` goes by, besides its own state.
#[derive(Clone, Copy, Debug, Default)]
pub struct Now {
    pub style: Style, pub locked: bool, pub typing: bool,
    pub pen_down: bool, pub pen_up_at: f64,
    /// An app drew a stroke since the last settle; `inking`: we did.
    pub penned: bool, pub inking: bool,
    pub finger_down: bool, pub finger_moved: bool, pub finger_up_at: f64,
    pub tapped: bool,
}

pub struct Refresh {
    /// Pictures not looked at yet: when the first and the last came up.
    first: Option<f64>, last: f64,
    live_seen: f64, scrolled_at: Option<f64>, busy_until: f64,
    /// To be drawn in greys.
    pub owed: Region,
    /// Driven in black and white since it was last cleaned: a trace may stay there.
    pub ghost: Region,
    /// Sent in black and white, but the app showed a new picture during the call: the driver may have copied that one, greys
    /// and all, and believes them drawn. Black and white once more puts it right, before any quality update.
    pub unsure: Region,
    clean: bool, show: Option<f64>, whole_until: f64, row_until: Option<f64>, tap_seen: u32, taps: u32,
    /// Every so many taps the screen is cleaned; 0 = never.
    pub clean_every: u32,
    blink: Blink,
}
impl Default for Refresh { fn default() -> Self { Self::new() } }

/// As wide as a list and no higher than a row, on the page.
fn is_row(r: Rect) -> bool { r.h >= H / 2 && r.w <= W / 10 }

impl Refresh {
    pub fn new() -> Refresh {
        Refresh { first: None, last: f64::MIN, live_seen: f64::MIN, scrolled_at: None, busy_until: 0.0, owed: Region::default(), ghost: Region::default(), unsure: Region::default(), clean: false, show: None, whole_until: 0.0, row_until: None, tap_seen: 0, taps: 0, clean_every: 20, blink: Blink::default() }
    }
    pub fn last_picture(&self) -> f64 { self.last }
    /// A picture came up that was not compared yet.
    pub fn unseen(&self) -> bool { self.first.is_some() }
    /// Nothing changed that is not on the panel in all its greys.
    pub fn drawn(&self) -> bool { self.first.is_none() && self.owed.get().is_none() && self.unsure.get().is_none() }
    /// All pictures so far were compared.
    pub fn seen(&mut self) { self.first = None; }
    pub fn busy(&self, t: f64) -> bool { t < self.busy_until }
    pub fn picture(&mut self, t: f64, now: &Now) {
        self.first.get_or_insert(t);
        self.last = t;
        if self.scrolling(t, now) || (now.finger_down && now.finger_moved) { self.scrolled_at = Some(t); }
    }
    /// Someone asked for a clean screen, or another screen came up whole.
    pub fn ask_clean(&mut self) { self.clean = true; }
    /// Look again, though Android has shown nothing new.
    pub fn look_again(&mut self, t: f64) { self.first.get_or_insert(t); }
    /// The Quick Panel opened: its picture is to be up at once.
    pub fn ask_show(&mut self, t: f64) { self.show = Some(t); }
    /// Taps so far, from the touch screen.
    pub fn tapped(&mut self, count: u32, style: Style) {
        let new = count.wrapping_sub(self.tap_seen);
        self.tap_seen = count;
        if style == Style::Quality { self.taps += new; }
        if self.clean_every > 0 && self.taps >= self.clean_every { self.taps = 0; self.clean = true; }
    }
    /// A finger moves the page, or it still runs from one.
    fn scrolling(&self, t: f64, now: &Now) -> bool {
        (now.finger_down && now.finger_moved) || self.scrolled_at.is_some_and(|s| t - s < AFTER_SCROLL_S && !now.finger_down && t - now.finger_up_at < FLING_S)
    }

    pub fn due(&self, t: f64, now: &Now) -> Due {
        let changed = self.first.is_some();
        if now.pen_down { return Due::Nothing; }
        if let Some(asked) = self.show.filter(|a| t - a < SHOW_S) {   // nothing slow before it: that would hold the panel
            return if self.last > asked && (t - self.last > 0.03 || t - asked > 0.12) && !self.busy(t) { Due::Show } else { Due::Nothing };
        }
        if self.busy(t) { return Due::Nothing; }
        let still = t - self.last;
        if self.clean { return if now.finger_down || (changed && still < 0.1 && t - self.first.unwrap() < 1.5) { Due::Nothing } else { Due::Clean }; }
        let moving = self.scrolling(t, now);
        if changed && self.last > self.live_seen && !now.penned && !now.inking {
            if now.style == Style::Speed || moving { return Due::Live; }
            if now.typing && (still >= QUIET_S || t - self.first.unwrap() >= TYPING_S) { return Due::Live; }
        }
        if moving || (!changed && self.owed.get().is_none() && self.unsure.get().is_none()) { return Due::Nothing; }
        if now.typing && !now.penned && !now.inking && self.unsure.get().is_none() { return Due::Nothing; }   // the greys wait for the end of the typing
        if self.row_until.is_some_and(|r| t < r) && !changed { return Due::Nothing; }
        let ink = now.penned || now.inking;
        if ink && t - now.pen_up_at < if now.inking { 1.0 } else { 0.35 } { return Due::Nothing; }
        let quiet = if ink { QUIET_PEN_S } else if now.locked { QUIET_LOCK_S } else { QUIET_S };
        let at_last = (!ink || t - now.pen_up_at >= INK_DONE_S) && !now.typing && self.first.is_some_and(|f| t - f >= AT_LAST_S);
        if still >= quiet || at_last { if self.unsure.get().is_some() { Due::Live } else { Due::Settle } } else { Due::Nothing }
    }

    /// The screen was compared: `found` changed (`sum` stands for its content). Returns what to send, if anything.
    pub fn settle(&mut self, t: f64, now: &Now, found: Option<Rect>, sum: u64) -> Option<Rect> {
        self.first = None;
        if let Some(r) = found { if !self.blink.is_one(t, r, sum) { self.owed.add(r); } }
        let at = if t < self.whole_until && self.owed.get().is_some() { Rect::ALL } else { self.owed.get()? };
        if is_row(at) && now.tapped {
            if t < *self.row_until.get_or_insert(t + ROW_S) { return None; }
        }
        self.row_until = None;
        Some(at)
    }
    /// The screen was compared for a fast picture.
    pub fn live(&mut self, found: Option<Rect>) -> Option<Rect> {
        self.live_seen = self.last;
        let mut all = self.unsure.take();
        if let Some(f) = found { all = Some(all.map_or(f, |a| union(a, f))); }
        all
    }

    /// An update went out at `t`, and the call was over at `end`.
    pub fn sent(&mut self, due: Due, at: Rect, t: f64, end: f64, battery: i32) {
        match due {
            Due::Nothing => {}
            Due::Live => { self.fast(at); self.busy_until = t + LIVE_S; }
            Due::Show => { self.show = None; self.fast(Rect::ALL); self.whole_until = t + 4.0; self.busy_until = end + 0.3; self.look_again(t); }
            Due::Settle => { self.greys(at, end, battery); }
            Due::Clean => { self.greys(Rect::ALL, end, battery); self.clean = false; self.ghost.take(); self.unsure.take(); self.first = None; self.taps = 0; }
        }
    }
    /// Black and white went out there: greys to come.
    pub fn fast(&mut self, at: Rect) { self.owed.add(at); self.ghost.add(at); }
    fn greys(&mut self, at: Rect, end: f64, battery: i32) {
        self.owed.take();
        if at == Rect::ALL { self.show = None; self.whole_until = 0.0; }
        self.busy_until = end + done_after(Wave::Quality, battery);
    }
    /// An app's request was sent, `large`: a quarter of the screen or more.
    pub fn answered(&mut self, at: Rect, large: bool, end: f64, battery: i32) {
        self.busy_until = end + done_after(Wave::Quality, battery) * if large { 1.0 } else { 0.5 };
        if self.owed.get().is_some_and(|o| common(o, at) == Some(o)) { self.owed.take(); }
    }
    pub fn hold(&mut self, until: f64) { self.busy_until = self.busy_until.max(until); }
    /// Everything before does not matter any more.
    pub fn forget(&mut self) { self.first = None; self.owed.take(); self.ghost.take(); self.unsure.take(); self.show = None; self.row_until = None; self.scrolled_at = None; }
    pub fn blinks(&self) -> i64 { self.blink.skipped }
}

/// A text cursor: the same small box over and over, back to what it was two pictures ago. Not worth an update each time.
#[derive(Default)]
struct Blink { at: Option<Rect>, t: f64, sums: [u64; 2], times: u32, skipped: i64 }
impl Blink {
    fn is_one(&mut self, t: f64, at: Rect, sum: u64) -> bool {
        let again = self.at == Some(at) && at.w <= 200 && at.h <= 200 && t - self.t < 1.5 && sum == self.sums[1];
        self.times = if again { self.times + 1 } else { 0 };
        (self.at, self.t, self.sums) = (Some(at), t, [sum, self.sums[0]]);
        let skip = self.times >= 2;
        self.skipped += skip as i64;
        skip
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const BOX: Rect = Rect { x: 100, y: 100, w: 600, h: 600 };
    const ROW: Rect = Rect { x: 900, y: 24, w: 160, h: 1136 };
    fn after(s: &mut Refresh, t: f64, now: &Now, d: Due) { assert_eq!(s.due(t, now), d, "at {t}"); }

    #[test]
    fn a_still_screen_is_drawn_once() {
        let (mut s, n) = (Refresh::new(), Now::default());
        after(&mut s, 1.0, &n, Due::Nothing);
        s.picture(1.0, &n);
        after(&mut s, 1.01, &n, Due::Nothing);
        after(&mut s, 1.03, &n, Due::Settle);
        let at = s.settle(1.03, &n, Some(BOX), 1).unwrap();
        s.sent(Due::Settle, at, 1.03, 1.05, 25);
        s.picture(1.06, &n);
        after(&mut s, 1.3, &n, Due::Nothing);   // the panel is busy
        after(&mut s, 1.6, &n, Due::Settle);
        assert_eq!(s.settle(1.6, &n, None, 0), None);
        after(&mut s, 9.0, &n, Due::Nothing);
    }
    #[test]
    fn a_restless_screen_is_drawn_all_the_same() {
        let (mut s, n) = (Refresh::new(), Now::default());
        let mut at = None;
        for i in 0..60 { let t = 1.0 + i as f64 * 0.016; s.picture(t, &n); if s.due(t + 0.001, &n) == Due::Settle { at = Some(t); break; } }
        assert!((at.unwrap() - 1.4).abs() < 0.02);
    }
    #[test]
    fn a_scroll_is_fast_and_ends_in_greys() {
        let mut s = Refresh::new();
        let mut n = Now { finger_down: true, finger_moved: true, ..Now::default() };
        let (mut live, mut t) = (0, 1.0);
        while t < 2.0 { s.picture(t, &n); if s.due(t, &n) == Due::Live { let at = s.live(Some(BOX)).unwrap(); s.sent(Due::Live, at, t, t + 0.02, 25); live += 1; } t += 0.016; }
        assert!((7..=9).contains(&live), "{live}");
        (n.finger_down, n.finger_up_at) = (false, t);
        s.due(t, &n);
        let last = t - 0.016;
        while s.due(t, &n) != Due::Settle { assert!(t < 3.0); if s.due(t, &n) == Due::Live { s.live(None); } t += 0.01; }
        assert!((t - last - AFTER_SCROLL_S).abs() < 0.03, "{}", t - last);
        assert_eq!(s.settle(t, &n, None, 0), Some(BOX));
    }
    #[test]
    fn a_tapped_row_gives_way_to_its_page() {
        let n = Now { tapped: true, ..Now::default() };
        let mut s = Refresh::new();
        s.picture(1.0, &n);
        assert_eq!(s.settle(1.03, &n, Some(ROW), 1), None);
        after(&mut s, 1.1, &n, Due::Nothing);
        s.picture(1.15, &n);
        after(&mut s, 1.18, &n, Due::Settle);
        assert!(s.settle(1.18, &n, Some(Rect::ALL), 2) == Some(Rect::ALL));
        let mut s = Refresh::new();   // no page came
        s.picture(1.0, &n);
        s.settle(1.03, &n, Some(ROW), 1);
        after(&mut s, 1.3, &n, Due::Settle);
        assert_eq!(s.settle(1.3, &n, None, 0), Some(ROW));
    }
    #[test]
    fn a_blinking_cursor_stops_costing_updates() {
        let (mut s, n) = (Refresh::new(), Now::default());
        let r = Rect { x: 8, y: 1680, w: 40, h: 144 };
        let sent = (0..20).filter(|i| { let t = 1.0 + *i as f64 * 0.5; s.picture(t, &n); let at = s.settle(t + 0.03, &n, Some(r), i % 2); if let Some(a) = at { s.sent(Due::Settle, a, t, t, 25); } at.is_some() }).count();
        assert!(sent <= 4, "{sent}");
    }
    #[test]
    fn the_quick_panel_shows_fast_then_whole_in_greys() {
        let (mut s, n) = (Refresh::new(), Now::default());
        s.ask_show(1.0);
        after(&mut s, 1.1, &n, Due::Nothing);
        s.picture(1.12, &n);
        after(&mut s, 1.125, &n, Due::Show);
        s.sent(Due::Show, Rect::ALL, 1.125, 1.145, 25);
        after(&mut s, 1.3, &n, Due::Nothing);
        after(&mut s, 1.46, &n, Due::Settle);
        assert_eq!(s.settle(1.46, &n, Some(BOX), 0), Some(Rect::ALL));
    }
    #[test]
    fn twenty_taps_bring_a_clean_after_the_finger() {
        let mut s = Refresh::new();
        s.tapped(19, Style::Quality); after(&mut s, 1.0, &Now::default(), Due::Nothing);
        s.tapped(20, Style::Quality); after(&mut s, 1.0, &Now { finger_down: true, ..Now::default() }, Due::Nothing); after(&mut s, 1.0, &Now::default(), Due::Clean);
    }
    #[test]
    fn typing_shows_before_it_pauses() {
        let (mut s, n) = (Refresh::new(), Now { typing: true, ..Now::default() });
        let mut t = 1.0;
        loop { s.picture(t, &n); if s.due(t, &n) == Due::Live { break; } t += 0.016; assert!(t < 1.4); }
        assert!(t >= 1.29);
    }
}

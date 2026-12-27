// SPDX-License-Identifier: AGPL-3.0-only
//! What our own apps ask for: they know when a page is finished, the engine can only guess. Boxes asked for together go as one.
use crate::area::{common, union};
use epd_hal::{Rect, H, W};

#[derive(Clone, Debug, PartialEq)]
pub struct Ask {
    pub at: Rect,
    /// Every pixel driven, to take away traces.
    pub full: bool,
    /// The app's own finished picture of just this box, grey bytes: Android's may come later.
    pub picture: Option<Vec<u8>>,
    /// The box is on the screen already as the app means it: no new picture will come.
    pub ready: bool,
    /// Never every pixel: a stroke the app has finished. Even a small box driven so flashes the whole panel.
    pub gentle: bool,
}

/// Android's picture is waited for no longer than this.
const WAIT_S: f64 = 0.35;

#[derive(Default)]
pub struct Asks { ask: Option<Ask>, at: f64 }
impl Asks {
    pub fn add(&mut self, a: Ask, t: f64) {
        self.at = t;
        self.ask = Some(match self.ask.take() {
            None => a,
            Some(b) => { let at = union(a.at, b.at); let picture = [a.picture.filter(|_| a.at == at), b.picture.filter(|_| b.at == at)].into_iter().flatten().next(); Ask { at, full: a.full || b.full, picture, ready: a.ready && b.ready, gentle: a.gentle && b.gentle } }
        });
    }
    pub fn waiting(&self) -> bool { self.ask.is_some() }
    /// The whole page is asked for: the ordinary clean-up stands aside.
    pub fn whole(&self) -> bool { self.ask.as_ref().is_some_and(|a| big(a.at, 9, 10)) }
    /// The box to send now. `picture_at`: when Android last showed a new picture.
    pub fn due(&mut self, t: f64, picture_at: f64) -> Option<Ask> {
        let a = self.ask.as_ref()?;
        if a.picture.is_none() && !a.ready && picture_at <= self.at && t - self.at < WAIT_S { return None; }
        self.ask.take()
    }
    pub fn forget(&mut self) { self.ask = None; }
}
pub fn big(r: Rect, part: u64, of: u64) -> bool { r.w as u64 * r.h as u64 * of >= W as u64 * H as u64 * part }
/// Every pixel driven? A small box where black and white went out before needs it, or a trace of what was rubbed out stays. A
/// large one never: the whole screen would flash.
pub fn drives_all(a: &Ask, ghost: Option<Rect>) -> bool { !a.gentle && !big(a.at, 1, 4) && (a.full || ghost.is_some_and(|g| common(g, a.at).is_some())) }

#[cfg(test)]
mod tests {
    use super::*;
    fn ask(x: u32, full: bool) -> Ask { Ask { at: Rect { x, y: 0, w: 100, h: 100 }, full, picture: None, ready: false, gentle: false } }
    #[test]
    fn waits_for_the_picture_but_not_for_ever() {
        let mut q = Asks::default();
        q.add(ask(0, false), 1.0); q.add(ask(200, true), 1.0);
        assert_eq!(q.due(1.1, 0.9), None);
        assert_eq!(q.due(1.1, 1.05), Some(Ask { at: Rect { x: 0, y: 0, w: 300, h: 100 }, full: true, picture: None, ready: false, gentle: false }));
        q.add(ask(0, false), 2.0);
        assert!(q.due(2.36, 1.0).is_some() && !q.waiting());
    }
    #[test]
    fn a_picture_only_for_exactly_its_box() {
        let mut q = Asks::default();
        q.add(Ask { picture: Some(vec![0; 10000]), ..ask(0, false) }, 1.0); q.add(ask(0, false), 1.0);
        assert!(q.due(1.0, 0.0).unwrap().picture.is_some());
        q.add(Ask { picture: Some(vec![0; 10000]), ..ask(0, false) }, 1.0); q.add(ask(50, false), 1.0);
        assert!(q.due(9.0, 0.0).unwrap().picture.is_none());
    }
    #[test]
    fn a_large_box_never_flashes() {
        assert!(!drives_all(&Ask { at: Rect::ALL, ..ask(0, true) }, Some(Rect::ALL)));
        assert!(drives_all(&ask(0, false), Some(Rect::ALL)) && drives_all(&ask(0, true), None) && !drives_all(&ask(0, false), None));
    }
}

// SPDX-License-Identifier: AGPL-3.0-only
//! The engine: one `pass` for each turn of the daemon's loop.
use crate::{area::{around, Region, BLOCKS_Y}, ask::{big, drives_all, Ask, Asks}, asleep::{Screen, Step}, follow::Follow, host::{change, change_shown, send_prepared, undo, BufferId, Host, Sent, Why}, ink::{Brush, Ink, SUB}, pen::{Digitizer, Do, Pen}, redraw::{Done, Quiet, Redraw}, refresh::{Due, Now, Refresh, Style}, tiles::{Mark, Tiles}, touch::Touch, watch::{Changed, Watch}};
use crate::{Mode, Picture, Rect, Request, Wave, H, W};

/// Settings, under the names epd.conf has.
#[derive(Clone, Debug)]
pub struct Config {
    /// How long a tile is held back after a send. The driver starts an update over one still being driven at once, so this is
    /// only the pace of the pictures (measured 2026-12-26).
    pub go103_flight_ms: i32,
    /// The least time between two rounds of pen sends.
    pub ink_min_ms: i32,
    /// Follow the pen in apps that draw their own ink.
    pub pen_eager: bool,
    /// Strokes are drawn again this long after the pen has gone; 0 = never.
    pub pen_idle_full_ms: i32,
    pub predict_ms: i32,
}
impl Config {
    /// The names `set` knows.
    pub const NAMES: [&'static str; 5] = ["go103_flight_ms", "ink_min_ms", "pen_eager", "pen_idle_full_ms", "predict_ms"];
    /// By its name in epd.conf. False: not one of the engine's.
    pub fn set(&mut self, name: &str, value: i32) -> bool {
        match name {
            "go103_flight_ms" => self.go103_flight_ms = value,
            "ink_min_ms" => self.ink_min_ms = value,
            "pen_eager" => self.pen_eager = value != 0,
            "pen_idle_full_ms" => self.pen_idle_full_ms = value,
            "predict_ms" => self.predict_ms = value,
            _ => return false,
        }
        true
    }
}
impl Default for Config { fn default() -> Self { Config { go103_flight_ms: 12, ink_min_ms: 11, pen_eager: true, pen_idle_full_ms: 1500, predict_ms: 12 } } }

/// Where the engine draws the ink itself.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pad { pub area: Rect, pub brush: Brush }
impl Pad {
    fn holds(&self, x: i32, y: i32) -> bool { let a = self.area; x >= a.x as i32 && y >= a.y as i32 && x < (a.x + a.w) as i32 && y < (a.y + a.h) as i32 }
}

/// What is in front of the user.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Front {
    pub app: String, pub pad: Option<Pad>,
    /// An app that draws its own ink, on a light page.
    pub follow_pen: bool,
    pub style: Style, pub locked: bool,
    /// Keys are being typed.
    pub typing: bool,
}

/// Early drawing requires the caller to know the canvas and brush.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub enum TrialMode {
    #[default] Off,
    ObserveFirst,
    PlainBlackPen,
}

pub struct Engine {
    pub(crate) config: Config, front: Front,
    pub(crate) pen: Pen, pub(crate) touch: Touch, pub(crate) ink: Ink, pub(crate) tiles: Tiles, pub(crate) follow: Follow, pub(crate) redraw: Redraw, pub(crate) refresh: Refresh, pub(crate) asks: Asks, pub(crate) screen: Screen, watch: Watch,
    sent_at: f64, strokes_in: String,
    /// This stroke is ours to draw; its first mark is still to come.
    inking: bool, first: bool,
    /// Ink went out since the last settle.
    penned: bool,
    asked_fast: bool,
    dry: Region,
    /// The buffer last compared; None: another picture came meanwhile.
    compared: Option<BufferId>,
    /// When the last turn began, and whether all it did was to look at the screen and find nothing.
    worked: f64, only_looked: bool,
    /// Android named another buffer, and draws its picture into it now.
    drawing: Option<Drawing>,
    trial: crate::trial::Trial,
}

fn paint(p: &mut Picture, at: Rect, grey: &[u8]) {
    for (y, row) in (at.y..).zip(grey.chunks_exact(at.w as usize)) { for (px, g) in p.row_mut(at.x, y, at.w).as_chunks_mut::<4>().0.iter_mut().zip(row) { *px = [*g, *g, *g, 255]; } }
}
/// A tapped row's shade belongs to the tap this long.
const ROW_AFTER_TAP_S: f64 = 0.8;
/// Android turns through two or three buffers, and a new picture is noticed by its buffer. After a turn longer than this, which is any
/// that looked at the whole screen and sent something, the same one may be back with another picture in it.
const ROUND_S: f64 = 0.03;
/// Android names the buffer of its next picture first, and the graphics chip draws into it only then: 3 ms later in a plain app,
/// 9 with Google's Ink API, 15 at the most (130 pictures, 2026-12-28). Before that the buffer holds the picture before the last,
/// without the newest ink. So its ink is waited for; after so long there was none.
const DRAWN_S: f64 = 0.016;
/// The same for everything but ink: ordinary apps' pictures were drawn after 6 ms at the most.
const PAGE_DRAWN_S: f64 = 0.008;
/// Between two turns while nothing happens.
const IDLE_S: f64 = 0.04;
struct Drawing { since: f64, changed: bool }
/// Writing goes on after a shorter rest than this.
const DRY_S: f64 = 0.3;

/// Pure black and white: a fast waveform leaves a grey undrawn while the driver counts it as drawn.
fn black_white(at: Rect, p: &mut Picture) {
    for y in at.y..at.y + at.h {
        for px in p.row_mut(at.x, y, at.w).as_chunks_mut::<4>().0 { let v = if (px[0] as u16 + 2 * px[1] as u16 + px[2] as u16) / 4 < 0x90 { 0 } else { 255 }; px[..3].fill(v); }
    }
}

impl Engine {
    pub fn new(config: Config, digitizer: Digitizer) -> Engine {
        Engine { config, front: Front::default(), pen: Pen::new(digitizer), touch: Touch::default(), ink: Ink::new(), tiles: Tiles::new(), follow: Follow::new(), redraw: Redraw::default(), refresh: Refresh::new(), asks: Asks::default(), screen: Screen::On,
            watch: Watch::new(), sent_at: 0.0, strokes_in: String::new(), inking: false, first: false, penned: false, asked_fast: false, dry: Region::default(), compared: None, worked: 0.0, only_looked: false, drawing: None, trial: Default::default() }
    }
    /// The picture on the screen counts as drawn.
    pub fn start(&mut self, host: &mut dyn Host) { self.known(host); }
    /// Explicitly scoped by the caller to a compatible foreground canvas.
    pub fn adaptive_trial(&mut self, mode: TrialMode) {
        if self.trial.mode != mode { self.trial.stop(); }
        self.trial.mode = mode;
    }
    pub fn reconstructed(&self) -> i64 { self.trial.sends }
    pub fn front(&mut self, front: Front) {
        if front.app != self.front.app || front.locked || !front.follow_pen || front.pad.is_some() { self.adaptive_trial(TrialMode::Off); }
        if front.app != self.front.app { self.asks.forget(); self.dry.take(); self.follow.leave(&mut self.tiles); self.penned = false; }
        if self.front.pad.is_some() && front.pad.is_none() { self.ink.clear(); }
        self.front = front;
    }
    pub fn ask(&mut self, a: Ask, t: f64) { self.asks.add(a, t); }
    /// An app has drawn a stroke in full where ours is: shown once the pen rests.
    pub fn ask_dry(&mut self, at: Rect) { self.dry.add(at); }
    /// An app wants a box at once, in black and white: a lasso, something dragged.
    pub fn ask_fast(&mut self, at: Rect) { self.tiles.mark(at, Mark::App); self.asked_fast = true; }

    /// One turn. `new_picture`: Android has shown another picture since the last one.
    pub fn pass(&mut self, host: &mut dyn Host, new_picture: bool) {
        let t = host.now();
        // not after a mere look: that takes long too, and would call for the next one for ever
        if self.worked > ROUND_S && !std::mem::take(&mut self.only_looked) { self.refresh.look_again(t); }
        self.turn(host, t, new_picture);
        self.worked = host.now() - t;
    }
    fn turn(&mut self, host: &mut dyn Host, t: f64, new_picture: bool) {
        while let Some(e) = host.touch_event() { self.touch.event(e, t); }
        self.touch.gone(t);
        if !self.screen.on() { self.sleeping(host, t, new_picture); return; }
        self.ink.lead_ms = self.config.predict_ms;
        let lost = self.pen.lost;
        self.read_pen(host, t);
        let mut ink_buffer = None;
        if self.trial.mode != TrialMode::Off {
            if self.pen.lost != lost || self.pen.rubs() || !self.follows() || self.touch.down {
                self.trial.stop();
            } else {
                let mark = self.trial.observe(host, false);
                if self.pen.down {
                    ink_buffer = mark;
                    if !new_picture && self.drawing.is_none() && t-self.refresh.last_picture() >= DRAWN_S &&
                        t-self.sent_at >= self.config.ink_min_ms as f64/1000.0 && self.trial.preview(host) {
                        self.sent_at = t;
                    }
                }
                if new_picture && !self.pen.down && ink_buffer.is_none() {
                    ink_buffer = self.trial.late_mark(host);
                }
            }
        }
        self.follow.arrive(host);
        if new_picture { self.refresh.picture(t, &self.now(t)); self.drawing = (self.follows() && self.follow.quick(t)).then_some(Drawing { since: t, changed: false }); }
        let mut drawn = new_picture;
        if let Some(d) = &mut self.drawing {
            let more = self.follow.redrawn(host);
            drawn = (d.changed && !more) || t - d.since >= DRAWN_S;   // begun, and nothing came since the last turn
            // The sparse redraw check can miss a mark already drawn when
            // this buffer first appears. Still require a subsequent quiet turn.
            d.changed |= more || (ink_buffer.is_some() && host.on_screen() == ink_buffer);
            if drawn { self.drawing = None; }
        }
        let fresh = self.drawing.is_none() && (self.follow.fresh(t) || (self.asked_fast && new_picture));
        if self.flush(host, t, fresh) > 0 && fresh { self.asked_fast = false; }
        if drawn {
            if self.follows() && !self.pen.down && ((self.touch.down && self.touch.dragged) || self.follow.opens_page(t, host, &self.watch)) { self.follow.no_ink(&mut self.tiles); self.penned = false; }
            if self.follows() {
                self.follow.picture(t, host, &mut self.tiles);
                self.flush(host, t, true);
            }
        }
        if self.follows() && self.drawing.is_none() {
            let moved = self.pen.down.then(|| self.pen.began.zip(self.pen.at).map_or((0, 0), |(a, b)| ((b.0 - a.0) / SUB, (b.1 - a.1) / SUB)));
            self.follow.look(t, if drawn { t } else { self.refresh.last_picture() }, moved, host, &mut self.watch, &mut self.tiles, &mut self.refresh.owed);
        }
        self.refresh.tapped(self.touch.taps, self.front.style);
        if t - self.refresh.last_picture() >= PAGE_DRAWN_S {
            self.answer(host);
            self.show(host);
            if !self.pen.down { self.trial.repair(host); }
        }
        if self.strokes_in != self.front.app { for white in self.redraw.forget(&mut self.tiles) { self.refresh.owed.add(white); } }
        let t = host.now();
        let quiet = Quiet { since_pen: t - self.pen.seen_at, since_picture: t - self.refresh.last_picture(), pen_down: self.pen.down, finger: self.touch.down, drawn: self.refresh.drawn() };
        for r in self.redraw.step(t, quiet, self.config.pen_idle_full_ms, host, &mut self.tiles) {
            match r { Done::Greys(at) => self.copied(host, at), Done::Swapped(at) => { self.refresh.unsure.add(at); self.refresh.owed.add(at); } }
        }
    }

    /// The settings, and how many updates go between two clean passes, as epd.conf has them now.
    pub fn configure(&mut self, config: Config, clean_every: u32) { (self.config, self.refresh.clean_every) = (config, clean_every); }
    /// Android turned the display on or off.
    pub fn display(&mut self, on: bool, t: f64) { if !on { self.adaptive_trial(TrialMode::Off); } self.screen.set(on, t); }
    pub fn display_on(&self) -> bool { self.screen.on() }
    /// The Quick Panel came up: show it fast.
    pub fn ask_show(&mut self, t: f64) { self.refresh.ask_show(t); }
    /// Clean the whole panel at the next chance: what is on the glass is not known.
    pub fn ask_clean(&mut self) { self.refresh.ask_clean(); }
    pub fn pen(&self) -> &Pen { &self.pen }
    pub fn touch(&self) -> &Touch { &self.touch }
    /// What the engine has counted, under the names the measuring scripts read.
    pub fn counters(&self) -> [(&'static str, i64); 10] {
        [("pen_resyncs", self.pen.found), ("syn_dropped", self.pen.lost), ("pen_eager_strokes", self.follow.strokes), ("pen_eager_frames", self.follow.pictures),
         ("pen_eager_scrolls", self.follow.scrolls), ("pen_eager_aways", self.follow.aways), ("pen_idle_fulls", self.redraw.boxes), ("pen_idle_flips", self.redraw.swaps), ("pred_draws", self.ink.tails_drawn), ("blinks_skipped", self.refresh.blinks())]
    }
    /// How long the loop may wait for the pen or a finger. `idle`: seconds since anything happened.
    pub fn pause(&self, idle: f64) -> f64 {
        match self.screen {
            Screen::On if self.drawing.is_some() => 0.001,
            Screen::On if self.pen.down => 0.004,
            Screen::On if idle < 2.0 || !self.refresh.drawn() => 0.012,
            Screen::On => IDLE_S,   // Android turns through its buffers: a wait longer than two pictures would miss some
            Screen::Off { .. } => 0.12,
            _ => 0.012,
        }
    }
    fn now(&self, t: f64) -> Now {
        let (p, f) = (&self.pen, &self.touch);
        Now { style: self.front.style, locked: self.front.locked, typing: self.front.typing, pen_down: p.down, pen_up_at: p.up_at, penned: self.penned, inking: self.front.pad.is_some() && self.penned,
            finger_down: f.down, finger_moved: f.moved, finger_up_at: f.up_at, tapped: f.tapped(t, ROW_AFTER_TAP_S) }
    }
    /// Takes over the screen as it is. Returns what changed since the last time, and what stands for its content.
    fn known(&mut self, host: &mut dyn Host) -> Option<(Option<Rect>, u64)> {
        let buffer = host.on_screen()?;
        self.compared = Some(buffer);
        self.refresh.seen();
        self.follow.compared();
        let (watch, mut found) = (&mut self.watch, None);
        if !host.read(buffer, Rect::ALL, &mut |p| found = watch.compare(p, 0..BLOCKS_Y, &mut Changed::default())) { return None; }
        // Seen now, for with the send to come the three buffers can go round once: the same one would then hold another picture.
        if host.on_screen() != self.compared { self.compared = None; }
        Some((found, found.map_or(0, |r| watch.sum(r))))
    }
    /// After an update: if a picture came up since the last comparison, the driver may have copied that one. Should the app go
    /// back to the one before, no comparison would show it, so the box is looked at again.
    fn copied(&mut self, host: &mut dyn Host, at: Rect) { if self.refresh.unseen() || host.on_screen() != self.compared { self.refresh.owed.add(at); } }
    /// Everything that is not under the pen.
    fn show(&mut self, host: &mut dyn Host) {
        let t = host.now();
        let now = self.now(t);
        let due = self.refresh.due(t, &now);
        let (request, why) = match due {
            Due::Nothing => return,
            Due::Settle | Due::Live if self.asks.whole() => return,   // the app says itself when its page is done
            Due::Settle => {
                if let Some(at) = self.tiles.take_doubt() { self.refresh.unsure.add(at); return; }
                if self.front.pad.is_some() { self.ink.clear(); }   // the app has drawn the strokes itself by now
                let Some((found, sum)) = self.known(host) else { return };
                let Some(at) = self.refresh.settle(t, &now, found, sum) else { self.only_looked = found.is_none(); return };
                (if self.front.style == Style::Speed { Request::fast(at) } else { Request::quality(at) }, Why::Settle)
            }
            Due::Live => { let Some((found, _)) = self.known(host) else { return }; let Some(at) = self.refresh.live(found) else { self.only_looked = true; return }; (Request::fast(at), Why::Live) }
            Due::Show => (Request::fast(Rect::ALL), Why::Live),
            Due::Clean => { self.known(host); (Request { mode: Mode::Full, ..Request::quality(Rect::ALL) }, Why::Clean) }
        };
        // Other pictures were named during the look, one or two, so that the buffer may even be the same again; and the last one may
        // be drawn just now. A change made meanwhile would leave old pixels in it.
        if request.wave == Wave::Fast && due != Due::Show { host.idle(PAGE_DRAWN_S); }
        let t = host.now();
        let taken = if request.wave == Wave::Fast {
            let sent = send_prepared(host, request, why, &mut |piece, p| black_white(piece, p));
            if sent == Sent::Swapped { self.refresh.unsure.add(request.at); }
            sent != Sent::Refused
        } else { host.send(request, why) };
        if !taken { self.refresh.owed.add(request.at); return; }   // tried again with the next turn
        let battery = host.battery_celsius();
        self.refresh.sent(due, request.at, t, host.now(), battery);
        self.copied(host, request.at);
        if self.penned && matches!(due, Due::Settle | Due::Clean) { self.penned = false; self.follow.forget(); }   // ink that comes now is drawn as anything else is
        if due == Due::Clean { self.tiles.take_doubt(); self.redraw.forget(&mut self.tiles); }
    }
    /// What the app in front asked for.
    fn answer(&mut self, host: &mut dyn Host) {
        let t = host.now();
        if self.refresh.busy(t) || self.pen.down { return; }
        if t - self.pen.up_at > DRY_S { if let Some(at) = self.dry.take() { self.asks.add(Ask { at, full: false, picture: None, ready: false, gentle: true }, t); } }
        let Some(a) = self.asks.due(t, self.refresh.last_picture()) else { return };
        if let (Some(grey), Some(buffer)) = (&a.picture, host.on_screen()) {
            if grey.len() == (a.at.w * a.at.h) as usize { change_shown(host, buffer, a.at, &mut |piece, p| paint(p, piece, &grey[((piece.y - a.at.y) * a.at.w) as usize..][..(piece.w * piece.h) as usize])); }
        }
        let (full, whole) = (drives_all(&a, self.refresh.ghost.get()), big(a.at, 9, 10));
        // Before the send: a picture that comes up during it is new. What changed outside the box is still to be drawn.
        if whole { if let Some((Some(found), _)) = self.known(host) { self.refresh.owed.add(found); } }
        let r = Request { mode: if full { Mode::Full } else { Mode::Changed }, ..Request::quality(a.at) };
        if !host.send(r, Why::Asked) { self.asks.add(Ask { ready: true, ..a }, t); return; }
        self.refresh.answered(a.at, big(a.at, 1, 4), host.now(), host.battery_celsius());
        self.copied(host, a.at);
        if whole { self.ink.clear(); }
    }
    fn sleeping(&mut self, host: &mut dyn Host, t: f64, new_picture: bool) {
        while host.pen_event().is_some() {}
        if new_picture { self.refresh.picture(t, &Now::default()); }
        match self.screen.step(t, self.refresh.last_picture(), || host.frames()) {
            Step::Nothing => {}
            Step::Look => {
                let Some(b) = host.on_screen() else { return };
                let mut dark = 0;
                host.read(b, Rect::ALL, &mut |p| dark = (0..H / 16).flat_map(|y| (0..W / 16).map(move |x| (x, y))).filter(|(x, y)| p.luma(x * 16, y * 16) < 64).count());
                self.screen.looked(t, dark * 2 >= (W / 16 * (H / 16)) as usize);
            }
            Step::Paint => { self.refresh.forget(); self.refresh.ask_clean(); self.redraw.forget(&mut self.tiles); }
            Step::DrawSleep => {
                let before = host.frames();
                let sent = host.sleep_picture().filter(|g| g.len() == (W * H) as usize).is_some_and(|g| {
                    // the kernel copies the buffer Android showed last, and with the display off nobody says which: into all
                    let mut kept = vec![];
                    for b in host.buffers() { if let Some(old) = change(host, b, Rect::ALL, &mut |piece, p| paint(p, piece, &g[(piece.y * W) as usize..][..(W * piece.h) as usize])) { kept.push((b, old)); } }
                    let sent = !kept.is_empty() && host.send(Request { mode: Mode::Full, ..Request::quality(Rect::ALL) }, Why::Sleep);
                    for (b, old) in kept { undo(host, b, Rect::ALL, &old); }
                    sent
                });
                self.screen.drawn(host.now(), if sent { before } else { None });
                self.ink.clear();
            }
        }
    }

    fn follows(&self) -> bool { self.config.pen_eager && self.front.follow_pen }

    fn read_pen(&mut self, host: &mut dyn Host, t: f64) {
        if self.pen.gone(t) { self.inking = false; self.trial.stop(); }
        let mut drew = false;
        while let Some(e) = host.pen_event() {
            match self.pen.event(e, t, || host.pen_now()) {
                Some(Do::Land) => { if self.trial.mode != TrialMode::Off { self.trial.stop(); } self.follow.land(); self.ink.new_stroke(); self.inking = false; self.first = true; }
                Some(Do::Lift) => { if self.trial.mode != TrialMode::Off { self.trial.lift(e.t); } self.no_tail(); self.ink.new_stroke(); self.inking = false; self.flush(host, t, false); }
                Some(Do::Rub) => self.ink.clear(),
                Some(Do::Point { from, missed, at, t: when }) => {
                    self.inking |= self.front.pad.is_some_and(|p| p.holds(at.0 / SUB, at.1 / SUB));
                    if !self.inking {
                        if self.trial.mode != TrialMode::Off && self.follows() && !self.pen.rubs() {
                            use crate::adaptive::{Pen as Phase, Sample};
                            self.trial.point(Sample { t: when, x: at.0/SUB, y: at.1/SUB, pressure: self.pen.pressure,
                                kind: if from.is_none() { Phase::Down } else { Phase::Move } });
                        }
                        if self.follows() { self.strokes_in.clone_from(&self.front.app); self.follow.point(from.or(missed).unwrap_or(at), at, host.now(), self.pen.down_at); }
                        continue;
                    }
                    let brush = self.front.pad.map(|p| p.brush).unwrap_or_default();
                    if self.pen.rubs() {   // the app takes ink away: its picture is sent there as it comes
                        if let Some(r) = from.and_then(|f| around((f.0 / SUB, f.1 / SUB), (at.0 / SUB, at.1 / SUB), brush.half_width + 12)) { self.tiles.mark(r, Mark::App); }
                    } else {
                        self.no_tail();
                        if let Some(r) = self.ink.line(from.unwrap_or(at), at, self.pen.pressure, &brush) { self.tiles.mark(r, Mark::Ink); }
                        self.ink.sample(at, when);
                    }
                    drew = true;
                    // The first mark does not wait for the rest of the batch: it is the one a person waits for.
                    let now = host.now();
                    if std::mem::take(&mut self.first) && self.flush(host, now, false) > 0 { drew = false; }
                }
                None => {}
            }
        }
        if !drew { return; }
        if self.pen.down && self.inking && !self.pen.rubs() {
            let pad = self.front.pad;
            if let Some(r) = self.ink.lead(|x, y| pad.is_some_and(|p| p.holds(x, y))) { self.tiles.mark(r, Mark::Ink); }   // never ahead out of the writing area
        }
        let now = host.now();
        self.flush(host, now, false);
    }
    fn no_tail(&mut self) { if let Some(r) = self.ink.take_back() { self.tiles.mark(r, Mark::Ink); } }

    /// Sends what is marked. `app`: the app's tiles too.
    fn flush(&mut self, host: &mut dyn Host, t: f64, app: bool) -> usize {
        if t - self.sent_at < self.config.ink_min_ms as f64 / 1000.0 { return 0; }
        let quick = app && self.follow.quick(t);
        let until = t + if quick || self.front.pad.is_some() { self.config.go103_flight_ms as f64 / 1000.0 } else { 0.137 };
        let mut sent = 0;
        for run in self.tiles.due(t, app, quick) {
            let request = Request::fast(run.rect());
            let mut swapped = false;
            let taken = if run.ink { self.stamp(host, request.at); host.send(request, Why::Pen) }
                else if quick {
                    if self.trial.mode != TrialMode::Off { self.trial.observe(host, true); }
                    let mut mask = self.trial.plan(t, request.at);
                    let area = mask.as_ref().map_or(request.at, |m| m.area);
                    let sent = send_prepared(host, Request::fast(area), Why::Pen, &mut |piece, p| {
                        if let Some(r) = crate::area::common(request.at, piece) { black_white(r, p); }
                        if let Some(m) = &mut mask { m.stamp(piece, p); }
                    });
                    if let Some(mask) = mask { self.trial.submitted(host, mask, sent); }
                    swapped = sent == Sent::Swapped;
                    sent != Sent::Refused
                }
                else { host.send(request, Why::Pen) };
            if !taken { continue; }
            self.tiles.sent(&run, until, quick && !run.ink, swapped);
            if swapped { self.follow.unsure(run.cells, &mut self.tiles); }
            self.refresh.fast(request.at);
            self.penned = true;
            self.sent_at = t;
            sent += 1;
        }
        sent
    }
    fn stamp(&mut self, host: &mut dyn Host, at: Rect) {
        let white = self.front.pad.is_some_and(|p| p.brush.white);
        let Some(buffer) = host.on_screen() else { return };
        if let Some(area) = self.ink.stamps(buffer, at) { host.edit(buffer, area, &mut |p| self.ink.stamp(buffer, at, white, p)); }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn every_name_is_a_setting() { let mut c = super::Config::default(); assert!(super::Config::NAMES.iter().all(|n| c.set(n, 1)) && !c.set("other", 1)); }
}

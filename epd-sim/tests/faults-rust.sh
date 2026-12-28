#!/bin/sh
# SPDX-License-Identifier: AGPL-3.0-only
# As faults.sh, for the Rust engine (../epd-engine): breaks a copy in one way at a time; its own tests or the simulator's must
# fail. Four at a time, 90 s each at the most.
#   sh tests/faults-rust.sh [name...]     all, or only the named ones
set -eu
here=$(cd "$(dirname "$0")/.." && pwd); tools=$(dirname "$here"); tmp=$(mktemp -d); trap 'rm -rf "$tmp"' EXIT
export EPD_ENGINE_C="$tools/epdbridge/cleanbuild/epdbridge.c" EPD_ENGINE=rust
copy() { mkdir "$1"; cp "$tools/Cargo.toml" "$tools/Cargo.lock" "$1/"; for c in epd-hal epd-engine epd-daemon epd-sim; do mkdir "$1/$c"; (cd "$tools/$c" && tar cf - --exclude ./target .) | tar xf - -C "$1/$c"; done; mkdir -p "$1/epdbridge"; ln -s "$tools/epdbridge/cleanbuild" "$1/epdbridge/cleanbuild"; }
check() { CARGO_TARGET_DIR="$2" limit 90 cargo test --no-fail-fast --manifest-path "$1/epd-engine/Cargo.toml" && a=0 || a=1; CARGO_TARGET_DIR="$2" limit 90 cargo test --no-fail-fast --manifest-path "$1/epd-sim/Cargo.toml" && [ $a = 0 ]; }
only=" $* "
# a command with a limit in seconds; its children go with it
limit() { perl -e '$s = shift; $p = fork; if (!$p) { setpgrp; exec @ARGV or exit 127 } $SIG{ALRM} = sub { kill "KILL", -$p; waitpid $p, 0; print "TIMED OUT after $s s\n"; exit 124 }; alarm $s; waitpid $p, 0; exit($? ? 1 : 0)' "$@"; }
fault() { # name, file, sed expression
    [ "$only" = "  " ] || case "$only" in *" $1 "*) ;; *) return ;; esac
    d="$tmp/$1"; copy "$d"; f="$d/epd-engine/src/$2"
    sed "$3" "$f" > "$d/x"; if cmp -s "$d/x" "$f"; then echo "STALE  $1: its line is not in $2 any more"; echo x >> "$tmp/bad"; return; fi
    cat "$d/x" > "$f"; cp -Rp "$tmp/base/target" "$d/target"   # the libraries, built once
    if check "$d" "$d/target" > "$d/log" 2>&1; then echo "MISSED $1"; echo x >> "$tmp/bad"
    elif grep -q '^TIMED OUT' "$d/log"; then echo "caught $1: a test did not come to an end"
    elif grep -q 'could not compile\|failed to run custom build' "$d/log"; then echo "BROKEN $1: does not compile"; echo x >> "$tmp/bad"
    else echo "caught $1: $(grep -c '^test .*FAILED' "$d/log") tests"; fi
    rm -rf "$d/target"
}
copy "$tmp/base"; check "$tmp/base" "$tmp/base/target" > "$tmp/log" 2>&1 || { cat "$tmp/log"; echo "the engine as it is must pass first" >&2; exit 1; }
fault greys-not-converted engine.rs 's/black_white(piece, p))/())/' &
fault picture-not-put-back host.rs 's/{ \*px = \*old; back += 1; }/{ back += 1; }/' &
fault redraw-skips-white redraw.rs 's/|p| tiles.whiten(at, p)/|_| ()/' &
fault redraw-forgets-greys redraw.rs 's/if t - self.white_at >= WHITE_S/if false/' &
wait
fault redraw-too-early redraw.rs 's/wait_ms as f64 \/ 1000.0/wait_ms as f64 \/ 10000.0/' &
fault redraw-in-full-mode redraw.rs 's/Request::quality(\*r)/Request { mode: epd_hal::Mode::Full, ..Request::quality(*r) }/' &
fault lost-piece-not-sent engine.rs 's/from.or(missed).unwrap_or(at)/from.unwrap_or(at)/' &
fault long-hold engine.rs 's/go103_flight_ms: 12/go103_flight_ms: 60/' &
wait
fault no-look-elsewhere follow.rs 's/tiles.mark_tile(tx, ty, Mark::App);/;/' &
fault trail-too-short trail.rs 's/const WAIT_S: f64 = 1.0/const WAIT_S: f64 = 0.13/' &
fault scroll-not-seen follow.rs 's/H as u64 \/ 5/H as u64 * 5/' &
fault settle-never refresh.rs 's/if still >= quiet || at_last {/if false {/' &
wait
fault ink-not-stamped engine.rs 's/self.ink.stamp(buffer, at, white, p)/()/' &
fault tail-not-taken-back ink.rs 's/p.set(k.1, k.2, v.0);//' &
fault tail-too-long ink.rs 's/lead_px: 18/lead_px: 60/' &
fault nib-too-thin ink.rs 's/((r \* 4.0 + 0.5) as i32).clamp(4, self.max)/4/' &
wait
fault settle-too-late refresh.rs 's/const QUIET_S: f64 = 0.02/const QUIET_S: f64 = 0.4/' &
fault never-at-last refresh.rs 's/t - f >= AT_LAST_S/false/' &
fault scroll-too-often refresh.rs 's/const LIVE_S: f64 = 0.115/const LIVE_S: f64 = 0.03/' &
fault typing-in-greys refresh.rs 's/if now.typing \&\& (still/if false \&\& (still/' &
fault strokes-flash engine.rs 's/gentle: true }/gentle: false }/' &
fault swap-ignored engine.rs 's/if sent == Sent::Swapped {/if false {/' &
wait
fault later-picture-forgotten engine.rs 's/if self.refresh.unseen() || host.on_screen() != self.compared/if false/' &
fault redraw-before-the-page engine.rs 's/drawn: self.refresh.drawn()/drawn: true/' &
fault row-at-once refresh.rs 's/const ROW_S: f64 = 0.25/const ROW_S: f64 = 0.0/' &
fault panel-after-the-greys refresh.rs 's/{ Due::Show } else { Due::Nothing };/{ Due::Show } else { Due::Settle };/' &
wait
fault asks-ignored engine.rs 's/^        self.answer(host);$//' &
fault wake-paints-the-black asleep.rs 's/if dark { \*lit_at = None }/if false { *lit_at = None }/' &
fault sleep-picture-stays engine.rs 's/for (b, old) in kept {/for (b, old) in kept.into_iter().take(0) {/' &
fault cursor-costs refresh.rs 's/let skip = self.times >= 2/let skip = false/' &
wait
fault first-ink-taken-for-old trail.rs 's/(now == BLANK).then_some(BLANK)/Some(now)/' &
fault swapped-ink-stays-lost engine.rs 's/if swapped {/if false {/' &
fault trail-outlives-the-settle engine.rs 's/self.penned = false; self.follow.forget();/self.penned = false;/' &
fault next-tile-stays-behind trail.rs 's/w.t >= since/w.t == since/' &
wait
fault page-taken-for-ink follow.rs 's/rows >= PAGE_ROWS/false/' &
fault finger-taken-for-ink engine.rs 's/(self.touch.down \&\& self.touch.dragged) ||/false ||/' &
fault ink-taken-for-a-scroll follow.rs 's/if !self.trail.is_near(tx, ty) { beside/if true { beside/' &
fault look-ends-with-the-pen follow.rs 's/if self.fresh(t) { WAIT_S } else { 0.3 }/0.3/' &
wait
fault any-settle-ends-the-wait engine.rs 's/if self.penned \&\& matches/if matches/' &
fault late-greys-not-converted follow.rs 's/< WAIT_S + FRESH_S/< WAIT_S/' &
fault doubt-forgotten engine.rs 's/if let Some(at) = self.tiles.take_doubt() {.*}$//' &
fault white-forgotten engine.rs 's/{ self.refresh.owed.add(white); }/{ let _ = white; }/' &
wait
fault animation-starves-after-ink refresh.rs 's/(!ink || t - now.pen_up_at >= INK_DONE_S)/!ink/' &
fault buffers-go-round engine.rs 's/if host.on_screen() != self.compared { self.compared = None; }//' &
fault stroke-outlives-its-app engine.rs 's/self.follow.leave(&mut self.tiles); self.penned = false;/self.follow.forget();/' &
fault clean-leaves-the-wait engine.rs 's/Due::Settle | Due::Clean) {/Due::Settle) {/' &
wait
fault newer-picture-painted-over host.rs 's/if px\[3\] == OURS {/if true {/' &
fault same-shade-not-noticed host.rs 's/untouched \&\& back == kept.ours/untouched/' &
fault changed-in-one-go host.rs 's/const ROWS: u32 = 16;/const ROWS: u32 = 1860;/' &
fault no-second-look engine.rs 's/const ROUND_S: f64 = 0.03;/const ROUND_S: f64 = 1e9;/' &
wait
fault looked-at-before-it-is-drawn engine.rs 's/const DRAWN_S: f64 = 0.016;/const DRAWN_S: f64 = 0.0;/' &
fault looks-for-ever engine.rs 's/self.worked = host.now() - t;/self.worked = 1.0;/' &
fault changed-while-it-is-drawn engine.rs 's/ host.idle(PAGE_DRAWN_S); / /' &
wait
[ ! -s "$tmp/bad" ] && echo "every fault was caught"

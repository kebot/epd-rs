#!/bin/sh
# SPDX-License-Identifier: AGPL-3.0-only
# Do the tests notice? Breaks a copy of the engine in one way at a time and expects the suite to fail each time.
# Needs nothing but cargo. Four at a time, each from a copy of one build of the libraries. sh tests/faults.sh
set -eu
here=$(cd "$(dirname "$0")/.." && pwd); src="$here/../epdbridge/cleanbuild"; tmp=$(mktemp -d); trap 'rm -rf "$tmp"' EXIT
fault() { # name, file, sed expression
    d="$tmp/$1"; mkdir "$d"; cp "$src/epdbridge.c" "$src/pen_eager.h" "$src/panel_geom.h" "$d/"
    sed "$3" "$d/$2" > "$d/x"; if cmp -s "$d/x" "$d/$2"; then echo "STALE  $1: its line is not in $2 any more"; echo x >> "$tmp/bad"; return; fi
    mv "$d/x" "$d/$2"
    cp -Rp "$tmp/base" "$tmp/t-$1"
    if EPD_ENGINE_C="$d/epdbridge.c" CARGO_TARGET_DIR="$tmp/t-$1" cargo test --no-fail-fast --manifest-path "$here/Cargo.toml" > "$d/log" 2>&1; then echo "MISSED $1"; echo x >> "$tmp/bad"
    elif grep -q 'could not compile\|failed to run custom build' "$d/log"; then echo "BROKEN $1: does not compile"; echo x >> "$tmp/bad"
    else echo "caught $1: $(grep -c '^test .*FAILED' "$d/log") tests"; fi
    rm -rf "$tmp/t-$1"
}
CARGO_TARGET_DIR="$tmp/base" cargo test --quiet --manifest-path "$here/Cargo.toml" > "$tmp/log" 2>&1 || { cat "$tmp/log"; echo "the engine as it is must pass first" >&2; exit 1; }
fault greys-not-converted epdbridge.c 's/int bw = plot_bw \&\&/int bw = 0 \&\&/' &
fault greys-not-put-back epdbridge.c 's/if (bw) bw_back(/if (0) bw_back(/' &
fault redraw-skips-white epdbridge.c 's/pe_whiten(row, l, t + y, w, pe_fast, TW, TILE);/;/' &
fault redraw-forgets-greys epdbridge.c 's/while (pe_qn > 0) {/while (pe_qn > 99) {/' &
wait
fault redraw-too-early pen_eager.h 's/since_pen >= wait_ms/since_pen >= 0.1 * wait_ms/' &
fault redraw-in-full-mode epdbridge.c 's/refresh_rect(WAVE_GC16, 0, (unsigned)pe_q/refresh_rect(WAVE_GC16, 1, (unsigned)pe_q/' &
fault lost-piece-not-sent pen_eager.h 's/last >= 0 ? last : lost >= 0 ? lost : here/last >= 0 ? last : here/' &
fault long-hold pen_eager.h 's/#define PEN_FLIGHT_MS 12/#define PEN_FLIGHT_MS 60/' &
wait
fault no-look-elsewhere epdbridge.c 's/tile_eager\[i\] = 1; owed = 1;/;/' &
fault tiles-off-by-one pen_eager.h 's/tiles\[y \/ tile \* tw + (l + x) \/ tile\]/tiles[y \/ tile * tw + (l + x) \/ tile + 1]/' &
fault scroll-not-seen pen_eager.h 's/box_px > screen_px \/ 5/box_px > screen_px * 5/' &
wait
fault notes-ink-only-in-one-buffer epdbridge.c 's/if (box_ink) plot_stamp(l, tp, w, h);/;/' &
fault notes-tail-not-taken-back epdbridge.c 's/fb_map\[r.off\] = fb_map\[r.off + 1\] = fb_map\[r.off + 2\] = r.orig;/;/' &
fault notes-tail-too-long epdbridge.c 's/cfg_predict_px = 18/cfg_predict_px = 60/' &
fault notes-nib-too-thin epdbridge.c 's/int q = (int)(r \* 4.0 + 0.5);/int q = 4;/' &
wait
[ ! -s "$tmp/bad" ] && echo "every fault was caught"

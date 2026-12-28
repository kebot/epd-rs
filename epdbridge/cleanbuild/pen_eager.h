/* SPDX-License-Identifier: AGPL-3.0-only
   Go 10.3, a pen in an app that draws its own ink (pen_eager in epdbridge.c): the plain decisions. Pure: no I/O, host-tested
   by test/pen_eager_test.c. */
#ifndef PEN_EAGER_H
#define PEN_EAGER_H
#include <string.h>

/* How long a tile is held back after a send. The driver starts an update over a tile that is still being driven at once and
   ends it 180 ms after its own call, whatever the gap (12 to 90 ms counted on the panel, 2026-12-26): a hold gains nothing,
   and 60 ms of it was half of the pen's delay. The value is the pace of the pictures and of the calls themselves. */
#define PEN_FLIGHT_MS 12
#define PEN_EAGER_HOT_S 0.13
#define PEN_EAGER_AWAY_S 0.10
#define PEN_EAGER_LOOK_S 0.30
#define PEN_EAGER_MOVE_PX 48   /* a page follows a finger or a pen only once it has gone a little way */

struct pe_box { int l, t, r, b; };   /* the last column and row included */

/* A changed block, by how long ago the pen passed its tile: 0 the pen is here, sent with each picture; 1 it changed again
   after the pen had passed (a preview line taken away); 2 away from the pen altogether (a panel, a shape's far corner). */
static int pe_block_kind(double ago) { return ago < PEN_EAGER_HOT_S ? 0 : ago > 0.6 ? 2 : 1; }

/* A page that moves under the pen: the pen has gone a way and a large part of the screen changed, thickly. */
static int pe_is_scroll(int dx, int dy, long box_px, long screen_px, long blocks, long all_blocks) {
    if (dx < 0) dx = -dx;
    if (dy < 0) dy = -dy;
    return (dx >= PEN_EAGER_MOVE_PX || dy >= PEN_EAGER_MOVE_PX) && box_px > screen_px / 5 && blocks > all_blocks / 25;
}

/* In how many parts, one with each picture: the whole screen in one go held the pen up 37 ms. Writing alone takes it slowly;
   while something changes away from the pen (a shape being drawn) two parts, or its edge trails behind. */
static int pe_parts(int away) { return away ? 2 : 6; }
/* The screen's block rows in [n] parts, looked at one after another: part k is rows *a to *b, *b not included. */
static void pe_part(int k, int n, int rows, int *a, int *b) { *a = rows * k / n; *b = rows * (k + 1) / n; }

/* Block rows a to b (b not included) of the new picture against the last one looked at, which takes them over. Marks the
   changed blocks in [seen], grows [box] round them (l > r = empty) and returns how many. */
static long pe_compare(const unsigned char *cur, unsigned char *prev, unsigned char *seen, int bw, int a, int b, struct pe_box *box) {
    long n = 0;
    for (int y = a; y < b; y++) for (int x = 0; x < bw; x++) {
        int k = y * bw + x, d = (int)cur[k] - (int)prev[k];
        if (d > 6 || d < -6) {
            seen[k] = 1; n++;
            if (box->l > box->r) { box->l = box->r = x; box->t = box->b = y; continue; }
            if (x < box->l) box->l = x;
            if (x > box->r) box->r = x;
            if (y < box->t) box->t = y;
            if (y > box->b) box->b = y;
        }
    }
    memcpy(prev + a * bw, cur + a * bw, (size_t)(b - a) * bw);
    return n;
}

/* Is it time to draw the strokes again? The pen neither down nor near, no finger, the page still. wait_ms 0 = never. */
static int pe_redraw_due(int pen_down, int finger, double since_pen, double since_frame, int wait_ms) {
    return wait_ms > 0 && !pen_down && !finger && since_pen >= wait_ms / 1000.0 && since_frame >= 0.3;
}

/* The marked tiles as boxes: those with fewer than [gap] free tiles between them share one. No two of the boxes are that near. Out of
   room, everything goes into one box. Returns how many; every marked tile is in exactly one. */
static int pe_group(const unsigned char *tiles, int tw, int th, int gap, struct pe_box *q, int max) {
    int n = 0;
    for (int ty = 0; ty < th; ty++) for (int tx = 0; tx < tw; tx++) {
        if (!tiles[ty * tw + tx]) continue;
        struct pe_box a = { tx, ty, tx, ty };
        while (a.r + 1 < tw && tiles[ty * tw + a.r + 1]) a.r++;
        tx = a.r;
        for (int k = 0; k < n; k++) {   /* near (or no room left): one box, looked at again from the start as it grew */
            if (n < max && !(q[k].l <= a.r + gap && a.l <= q[k].r + gap && q[k].t <= a.b + gap && a.t <= q[k].b + gap)) continue;
            if (q[k].l < a.l) a.l = q[k].l;
            if (q[k].t < a.t) a.t = q[k].t;
            if (q[k].r > a.r) a.r = q[k].r;
            if (q[k].b > a.b) a.b = q[k].b;
            q[k] = q[--n]; k = -1;
        }
        q[n++] = a;
    }
    return n;
}

/* One pixel row of a box: white where its tile is marked, the rest as it is. row: the box's first pixel, 4 bytes each. */
static void pe_whiten(unsigned char *row, unsigned l, unsigned y, unsigned w, const unsigned char *tiles, unsigned tw, unsigned tile) {
    for (unsigned x = 0; x < w;) {
        unsigned n = tile - (l + x) % tile;
        if (n > w - x) n = w - x;
        if (tiles[y / tile * tw + (l + x) / tile]) memset(row + (size_t)x * 4, 255, (size_t)n * 4);
        x += n;
    }
}

/* Where the next piece of the line starts: the last point seen; after lost events the last one before them, so that the
   part between is sent too; else the point itself. -1 = none. */
static int pe_from(int last, int lost, int here) { return last >= 0 ? last : lost >= 0 ? lost : here; }

/* EVIOCGKEY's answer: is this key down? */
static int key_bit(const unsigned char *kb, unsigned code) { return kb[code / 8] >> (code % 8) & 1; }

/* The touch chip's drv_irq text after a sleep */
static int touch_irq_off(const char *s) { return strstr(s, "DISABLED") != NULL; }
#endif

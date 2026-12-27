/* SPDX-License-Identifier: AGPL-3.0-only
   The tablet round the engine's own functions (engine_state.inc and engine_code.inc, cut out of epdbridge.c by build.rs):
   clock, pen, picture and panel come from the simulator. Only what those functions touch is here. Three things are
   stand-ins and not the engine's code; each says so: sim_pass, settle_tick and the app checks of pen_eager_ok. */
#include <errno.h>
#include <math.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

/* what the simulator (src/engine.rs) gives */
struct input_event { struct { long tv_sec, tv_usec; } time; unsigned short type, code; int value; };
struct input_absinfo { int value, minimum, maximum, fuzz, flat, resolution; };
double sim_now(void);
int sim_pen_read(struct input_event *ev);                                  /* 1 = one event */
int sim_pen_abs(int code);
void sim_pen_keys(unsigned char *kb, int n);
unsigned char *sim_plane(uint32_t *id);                                    /* the picture on the plane now, 4 bytes a pixel */
int sim_update(unsigned l, unsigned t, unsigned w, unsigned h, int wave, int full, int why);
void sim_spend(double ms);

enum { EV_SYN, EV_KEY, EV_REL, EV_ABS };
enum { SYN_REPORT = 0, SYN_DROPPED = 3, ABS_X = 0, ABS_Y = 1, ABS_PRESSURE = 24 };
enum { BTN_TOOL_PEN = 0x140, BTN_TOOL_RUBBER = 0x141, BTN_TOOL_BRUSH = 0x142, BTN_TOUCH = 0x14a, BTN_STYLUS = 0x14b, BTN_STYLUS2 = 0x14c, KEY_MAX = 0x2ff };
enum { WHY_PEN, WHY_WHITE, WHY_GREY, WHY_SETTLE };

#include "panel_geom.h"
#include "pen_eager.h"

#define SCREEN_MAX 2496
#define SCREEN_W scr_w
#define SCREEN_H scr_h
#define TILE_MIN 16
#define TW_MAX ((SCREEN_MAX + TILE_MIN - 1) / TILE_MIN)
#define TH_MAX ((SCREEN_MAX + TILE_MIN - 1) / TILE_MIN)
#define TW ((SCREEN_W + TILE - 1) / TILE)
#define TH ((SCREEN_H + TILE - 1) / TILE)
#define BLK 8
#define BW ((SCREEN_W + BLK - 1) / BLK)
#define BH ((SCREEN_H + BLK - 1) / BLK)
#define BW_MAX (SCREEN_MAX / BLK)
#define BH_MAX (SCREEN_MAX / BLK)
#define WAVE_A2 1
#define WAVE_A2_REAL 4
#define WAVE_GC16 2
#define IS_GO103 1
#define UPD_PARTIAL 0
#define UPD_FLAG_DRIVE 0
#define SRC_PLOT 0
static int scr_w = 2480, scr_h = 1860;
struct ebc_update { unsigned top, left, width, height, waveform_mode, update_mode, update_marker; int temp; unsigned flags; };
struct plot_req { unsigned l, t, w, h; int wave; };

/* the rest of the daemon, as it is while someone draws. in_notes: in our own notes app, whose ink the engine draws itself */
static int in_notes;
static const char fg_pkg[] = "sim.app";
static int booted = 1, own_ui, in_keyguard, screen_off, sleeping, boot_hold, panel_final, cfg_pen = 1, cfg_ink = 1, cfg_dump_mask, cfg_hover_warm, cfg_tap_px,
    cfg_wet_tone, cfg_ink_aa = 1, cfg_ink_press = 1, cfg_nib_round = 1, dc_stage, pad_ink_white, ink_w = 3, cfg_cut_stroke, cfg_trace, cfg_send_trace, cfg_plot_passes = 1, fg_mode, regions = 1, have_prev, pen_fd = 3;
static double hold_until, busy_until;
static int pen_down, pen_hover, pen_side, pen_eraser, pen_plot, pen_x = -1, pen_y = -1, pen_pressure, pen_moved, pen_sx = -1, pen_sy = -1, last_ix = -1, last_iy = -1,
    last_ix4 = -1, last_iy4 = -1, px0 = -1, first_mark_pending, stroke_snap_wanted, stroke_first_done, batch_pending, wet_k = 64, t_down, py0, px1, py1;
static unsigned char bayer8[64];   /* pencil tones: not used here */
static double pen_down_at, pen_up_at, pen_last_ev, batch_ev0, tr_ev, tr_read, tr_paint, tr_flush, tr_io_in, tr_io_out, last_frame, first_ms[64], plot_last_submit, plot_last_sub_ms, plot_worst_ms;
static int tr_want, first_i, first_n, plot_ioctl_last_errno, a2_dirty, a2_ghost, dirty, gx0, gy0, gx1, gy1, pad_tone_lo, pad_tone_hi;
static char pad_owner[1];
static long pen_events, pen_strokes, syn_dropped, plot_held, plot_waits, plot_capped, plot_tiles, ink_updates, plot_ioctl_err, first_mark_flushes, hover_warm,
    dbg_side, dbg_syn_seen, dbg_no_ink, dbg_no_xy, dbg_not_moved, dbg_not_allowed, dbg_eraser, dbg_syn, dbg_sent;
static unsigned marker; static unsigned long plane_write_pass, loop_pass;
static unsigned char *fb_map; static uint32_t fb_mapped_id; static unsigned fb_pitch, fb_w, fb_h;
static unsigned char prev_blk[BW_MAX * BH_MAX];
static unsigned rx, ry, rw, rh; static int pending;                         /* changes the settle must know of */
static int ux0 = 1 << 30, uy0 = 1 << 30, ux1 = -1, uy1 = -1;                /* what went out two-tone since the last quality pass */

#include "engine_state.inc"
/* what an older engine (EPD_ENGINE_C) does not have yet */
#ifdef NO_plot_bw
static int plot_bw;
#endif
#ifdef NO_pe_fast
static unsigned char pe_fast[TW_MAX * TH_MAX]; static int pe_fast_any;
#endif
#ifdef NO_pen_ev_at
static double pen_ev_at; static char pe_pkg[128];
#endif
#ifdef NO_pe_lost_x
static int pe_lost_x, pe_lost_y;
#endif
#ifdef NO_cfg_pen_idle_full
static int cfg_pen_idle_full; static long pe_fulls;
#endif
#ifdef NO_pe_q
static int pe_qn; static double pe_q_at; static long pe_full_flips;
#endif
static int want_full, flash_owed; static double pe_full_for;   /* the engine of cb3e13a: a full refresh once the pen is away */

static double now(void) { return sim_now(); }
static int plot_fb(void) { fb_map = sim_plane(&fb_mapped_id); fb_pitch = scr_w * 4; fb_w = scr_w; fb_h = scr_h; return 1; }
static int why_now = WHY_PEN;   /* the idle redraw's white goes through plot_ioctl like the pen's own sends */
static int eng_ioctl_update(struct ebc_update *u) { return sim_update(u->left, u->top, u->width, u->height, u->waveform_mode, u->update_mode != UPD_PARTIAL, why_now); }
static int refresh_rect(int wave, int full, unsigned l, unsigned t, unsigned w, unsigned h) { return sim_update(l, t, w, h, wave, full, WHY_GREY); }
static int wave_two_tone(int w) { return w == WAVE_A2 || w == WAVE_A2_REAL; }
static int pen_wave(void) { return WAVE_A2; }
static int wave_ms(int w) { return wave_two_tone(w) ? 127 : 450; }
static int pool_pending(void) { return 0; }
static int plot_ioctl(struct plot_req r);
static int pool_submit(unsigned l, unsigned t, unsigned w, unsigned h, int wave) { return plot_ioctl((struct plot_req){ l, t, w, h, wave }); }
static void union_add(unsigned l, unsigned t, unsigned w, unsigned h) {
    if ((int)l < ux0) ux0 = l; if ((int)t < uy0) uy0 = t; if ((int)(l + w) > ux1) ux1 = l + w; if ((int)(t + h) > uy1) uy1 = t + h;
}
static void box_add(int *a, int *b, int *c, int *d, unsigned l, unsigned t, unsigned w, unsigned h) {}
static void send_trace(unsigned m, int src, int wave, int full, unsigned l, unsigned t, unsigned w, unsigned h, int rc, long frames) {}
static void fb_sync(int start, int write) {}
static void cache_flush_inval(const void *p, size_t n) {}
static void pool_start(void) {}
/* the app checks: an app that draws its own ink, or our notes app with the whole page as its writing area */
static int owned_pkg(const char *p) { return in_notes; }
static int selfclean_pkg(const char *p) { return 0; }
static int night_theme_now(void) { return 0; }
static int plot_allowed_at(int x, int y) { return in_notes; }
static int nib_press(void) { return 1; }
static int nib_w(void) { return ink_w; }
static void dc_end(void) {}
static void mask_dump(void) {}
static void cut_set(int v) {} static void apply_mode(int m) {} static void pen_mark(void) {} static void lat_add(double a, double b, double c, double d) {}
static void pen_to_panel(int x, int y, int *sx, int *sy) { *sx = x; *sy = y; }
static void pen_to_panel_sub(int x, int y, int *sx, int *sy) { *sx = x * 4; *sy = y * 4; }

#define EVIOCGABS(c) (0x100 + (c))
#define EVIOCGKEY(n) (0x10000 + (int)(n))
static int sim_ioctl(int fd, int rq, void *p) {
    if (rq >= 0x10000) sim_pen_keys(p, rq - 0x10000); else ((struct input_absinfo *)p)->value = sim_pen_abs(rq - 0x100);
    return 0;
}
#define read(fd, p, n) (sim_pen_read(p) ? (long)(n) : -1L)
#define ioctl(fd, rq, p) sim_ioctl(fd, rq, p)
#define fprintf(...) ((void)0)
/* the whole-screen comparison, which the look of older engines used: 37 ms in one go */
static unsigned char cur_blk[BW_MAX * BH_MAX]; static int look_paid;
static int detect_region(void) {
    static unsigned sum[BW_MAX * BH_MAX]; static unsigned char seen[BW_MAX * BH_MAX];
    plot_fb(); memset(sum, 0, sizeof sum);
    for (int y = 0; y < SCREEN_H; y++) blk_row(sum, 0, SCREEN_W, SCREEN_H, y, fb_map + (size_t)y * fb_pitch, SCREEN_W);
    blk_done(sum, 0, SCREEN_W, SCREEN_H, SCREEN_H, cur_blk); sim_spend(37); look_paid = 1;
    struct pe_box b = { 1, 1, 0, 0 };
    if (!pe_compare(cur_blk, prev_blk, seen, BW, 0, BH, &b)) return 0;
    rx = b.l * BLK; ry = b.t * BLK; rw = (b.r - b.l + 1) * BLK; rh = (b.b - b.t + 1) * BLK;
    if (rx + rw > (unsigned)SCREEN_W) rw = SCREEN_W - rx; if (ry + rh > (unsigned)SCREEN_H) rh = SCREEN_H - ry;
    return 1;
}
#include "engine_code.inc"
#ifdef NO_pen_idle_full_tick
static void pen_idle_full_tick(double t) {}
#endif

#undef read
#undef ioctl
#undef fprintf

/* Stand-in for the daemon's settle (main loop, epdbridge.c): once the page has been still for go103_hold_ms and the pen up for
   settle_pen_ms, one quality pass over everything that changed or went out two-tone. In Notes about 1.1 s after the last lift, as
   recorded on the tablet (2026-12-26). */
static void settle_tick(double t) {
    if (!(a2_dirty || pending || dirty) || pen_down || t_down || t - last_frame < 0.6 || t - pen_up_at < (in_notes ? 1.0 : 0.35)) return;
    if (in_notes) ink_mask_clear();   /* the app has drawn the strokes itself by now */
    if (want_full) { want_full = flash_owed = a2_dirty = pending = dirty = 0; plot_fb(); sim_update(0, 0, SCREEN_W, SCREEN_H, WAVE_GC16, 1, WHY_SETTLE); ux0 = uy0 = 1 << 30; ux1 = uy1 = -1; return; }
    if (pending) union_add(rx, ry, rw, rh);
    if (detect_region()) union_add(rx, ry, rw, rh);
    a2_dirty = pending = dirty = 0;
    if (ux1 < 0) return;
    if (ux1 > SCREEN_W) ux1 = SCREEN_W; if (uy1 > SCREEN_H) uy1 = SCREEN_H;
    sim_update(ux0, uy0, ux1 - ux0, uy1 - uy0, WAVE_GC16, 0, WHY_SETTLE);
    ux0 = uy0 = 1 << 30; ux1 = uy1 = -1;
}

int sim_set(const char *key, int v) {   /* the names of epd.conf */
    if (!strcmp(key, "go103_flight_ms")) cfg_go103_flight = v;
    else if (!strcmp(key, "pen_idle_full_ms")) cfg_pen_idle_full = v;
    else if (!strcmp(key, "pen_eager")) cfg_pen_eager = v;
    else if (!strcmp(key, "ink_min_ms")) cfg_ink_min_ms = v;
    else if (!strcmp(key, "predict_ms")) cfg_predict_ms = v;
    else return 0;
    return 1;
}

/* a fresh start of the daemon; the simulator's first picture counts as seen */
void sim_start(int w, int h, int notes) {
    static int kept, d_flight, d_idle, d_eager, d_min, d_pred;
    if (!kept) { kept = 1; d_flight = cfg_go103_flight; d_idle = cfg_pen_idle_full; d_eager = cfg_pen_eager; d_min = cfg_ink_min_ms; d_pred = cfg_predict_ms; }
    cfg_go103_flight = d_flight; cfg_pen_idle_full = d_idle; cfg_pen_eager = d_eager; cfg_ink_min_ms = d_min; cfg_predict_ms = d_pred;
    in_notes = notes; scr_w = w; scr_h = h;
    if (ink_mask) ink_mask_clear();
    mask_l = -1; pred_on = pred_rec_n = 0; pred_reset();
    pe_at = 0; pen_eager_look(0);   /* its half-done comparison is dropped */
    memset(tile_ink, 0, sizeof tile_ink); memset(tile_eager, 0, sizeof tile_eager); memset(tile_until, 0, sizeof tile_until); memset(tile_pass2, 0, sizeof tile_pass2);
    memset(tile_pen_at, 0, sizeof tile_pen_at); memset(pe_fast, 0, sizeof pe_fast); memset(pe_ring, 0, sizeof pe_ring); memset(pe_pkg, 0, sizeof pe_pkg);
    want_full = flash_owed = 0; pe_full_for = 0;
    pe_fast_any = pe_qn = pe_off = pe_away = 0; pe_head = 0; pe_frame_at = pe_look_at = pe_q_at = pen_ev_at = 0; pe_lost_x = pe_lost_y = -1;
    pred_draws = pe_strokes = pe_frames = pe_scrolls = pe_aways = pe_fulls = pe_full_flips = pen_resyncs = syn_dropped = plot_held = plot_waits = plot_box_busy = 0;
    pen_down = pen_hover = pen_side = pen_eraser = pen_plot = pen_moved = first_mark_pending = batch_pending = 0;
    pen_x = pen_y = pen_sx = pen_sy = last_ix = last_iy = last_ix4 = last_iy4 = px0 = -1; pen_pressure = 0;
    pen_down_at = pen_up_at = pen_last_ev = last_frame = plot_last_submit = plot_last_flush = batch_ev0 = 0;
    a2_dirty = pending = dirty = 0; ux0 = uy0 = 1 << 30; ux1 = uy1 = -1;
    static unsigned sum[BW_MAX * BH_MAX]; memset(sum, 0, sizeof sum); plot_fb();
    for (int y = 0; y < SCREEN_H; y++) blk_row(sum, 0, SCREEN_W, SCREEN_H, y, fb_map + (size_t)y * fb_pitch, SCREEN_W);
    blk_done(sum, 0, SCREEN_W, SCREEN_H, SCREEN_H, prev_blk); have_prev = 1;
}

/* Stand-in for one turn of the daemon's main loop: the calls the pen path has there, in the same order. */
void sim_pass(int new_picture) {
    double t = now();
    cfg_flight_ms = in_notes ? cfg_go103_flight : -1;   /* as the daemon pins it while the notes app is in front */
    pen_tick(t);
    plot_flush(t, pe_frame_at > 0 && t - pe_frame_at < 0.25);
    if (new_picture) {
        dirty = 1; last_frame = t;
        pen_eager_frame(t);
        plot_flush(t, 1);
        double ran = pe_look_at; int away = pe_away; look_paid = 0; pen_eager_look(t);
        if (pe_look_at != ran && !look_paid) sim_spend(37.0 / pe_parts(away));
    }
    settle_tick(now());
    why_now = WHY_WHITE; pen_idle_full_tick(now()); why_now = WHY_PEN;
}

long sim_counter(const char *k) {   /* the names of pen_stats */
    return !strcmp(k, "syn_dropped") ? syn_dropped : !strcmp(k, "pen_resyncs") ? pen_resyncs : !strcmp(k, "pen_eager_scrolls") ? pe_scrolls : !strcmp(k, "pen_eager_aways") ? pe_aways
        : !strcmp(k, "pen_eager_frames") ? pe_frames : !strcmp(k, "pen_eager_strokes") ? pe_strokes : !strcmp(k, "pen_idle_fulls") ? pe_fulls : !strcmp(k, "pen_idle_flips") ? pe_full_flips : !strcmp(k, "predict_draws") ? pred_draws : -1;
}

int sim_frames(int wave, int celsius) { return go103_frames(wave, celsius); }

/* The C engine's rule for what may be sent, for tests/driver_parity.rs. */
int sim_send_clip(unsigned *l, unsigned *t, unsigned *w, unsigned *h, unsigned *wave, unsigned *mode) { return send_clip(l, t, w, h, wave, mode, 2480, 1860); }

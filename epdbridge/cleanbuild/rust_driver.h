// SPDX-License-Identifier: AGPL-3.0-only
/* The Go 10.3's panel driver calls in Rust (tools/epd-hal, src/engine.rs; the two must agree). Compiled in with
   -DEPD_RUST_DRIVER by ../build-go103.sh; without it, and on the other devices, the C code beside each call does the work.
   Key rust_driver=0 goes back to the C code in a running engine. */
#ifndef RUST_DRIVER_H
#define RUST_DRIVER_H
#include <stddef.h>
#include <stdint.h>
struct ebc_update;
struct epd_rs_known { uint32_t fb, name; };
struct epd_rs_screen { int known; uint32_t plane, fb, name, handle, width, height, pitch; int dmabuf, writable; unsigned char *map; size_t len; };
#ifdef EPD_RUST_DRIVER
static _Atomic int cfg_rust_driver = 1;
#define RUST_DRIVER (IS_GO103 && cfg_rust_driver)
int epd_rs_send(int ebc, struct ebc_update *u);
int epd_rs_status(char *out, size_t n);
int64_t epd_rs_frames(const char *text);
int epd_rs_planes(int card, uint32_t *out, uint32_t max);
int64_t epd_rs_shown(int card, uint32_t id, int crtc);
int epd_rs_screen(int card, const uint32_t *planes, uint32_t n_planes, const struct epd_rs_known *known, uint32_t n_known, uint32_t current, int take_new, struct epd_rs_screen *out);
int epd_rs_sync(int dmabuf, int start, int write);
#endif
#endif

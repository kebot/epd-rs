#!/bin/sh
# SPDX-License-Identifier: AGPL-3.0-only
# The Go 10.3's display engine, its driver calls in Rust: sh build-go103.sh OUTPUT_FILE
# Needs the Android NDK (NDK=..., or the newest under ~/Library/Android/sdk/ndk) and Rust with the target aarch64-linux-android.
set -eu
out=${1:?an output file}; here=$(cd "$(dirname "$0")" && pwd)
[ -n "${NDK:-}" ] || NDK=$(find "$HOME/Library/Android/sdk/ndk" -mindepth 1 -maxdepth 1 | sort -V | tail -1)
tool=$(find "$NDK/toolchains/llvm/prebuilt" -mindepth 1 -maxdepth 1 | head -1)
cargo rustc --quiet --release --locked --lib --crate-type staticlib --features engine --target aarch64-linux-android --manifest-path "$here/../epd-hal/Cargo.toml"
"$tool/bin/aarch64-linux-android30-clang" -static -O2 -march=armv8-a -mno-outline-atomics -w -DEPD_RUST_DRIVER -I"$tool/sysroot/usr/include/drm" \
  "$here/cleanbuild/epdbridge.c" "$here/../target/aarch64-linux-android/release/libepd_hal.a" -o "$out" -lm

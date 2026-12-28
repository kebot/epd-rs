#!/bin/sh
# SPDX-License-Identifier: AGPL-3.0-only
# The display program for the Go 10.3: sh build.sh OUTPUT_FOLDER   -> epdbridge (Rust) and epdbridge-c (the C engine: helper and fallback)
# Needs the Android NDK (NDK=..., or the newest under ~/Library/Android/sdk/ndk) and Rust with the target aarch64-linux-android.
set -eu
out=${1:?an output folder}; here=$(cd "$(dirname "$0")" && pwd); mkdir -p "$out"
[ -n "${NDK:-}" ] || NDK=$(find "$HOME/Library/Android/sdk/ndk" -mindepth 1 -maxdepth 1 | sort -V | tail -1)
tool=$(find "$NDK/toolchains/llvm/prebuilt" -mindepth 1 -maxdepth 1 | head -1)
export NDK CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER="$tool/bin/aarch64-linux-android30-clang"
cargo build --quiet --release --locked --target aarch64-linux-android --manifest-path "$here/Cargo.toml"
cp "$here/../target/aarch64-linux-android/release/epdbridge" "$out/epdbridge"
sh "$here/../epdbridge/build-go103.sh" "$out/epdbridge-c"

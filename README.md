# epd-rs

An E Ink display engine in Rust, and a simulator to test it without a device. It decides what goes to the panel, when, and with
which waveform: ink at once, scrolling fast, greys when the page rests. Runs on the Boox Go 10.3 (Gen 1) under
[BookedOS](https://bookedos.dev), for whose C engine it was written as a replacement.

[How Fast Ink works](docs/fast-ink.md) follows a stroke from the stylus to the panel and explains why Notes and third-party apps take different paths.

| Crate | What it is |
|---|---|
| [`epd-engine`](epd-engine/README.md) | The engine: the decisions. No system calls, no `unsafe`; the device is behind the trait `host::Host` |
| [`epd-hal`](epd-hal/README.md) | BOOX's closed panel driver from Rust: send an update, reach the screen's picture, read the frame counter |
| [`epd-daemon`](epd-daemon/README.md) | The engine as a program on the tablet |
| [`epd-sim`](epd-sim/README.md) | A model of the panel and its driver, with recordings from the tablet, and `epdctl` to look inside a run |

## Use it

```toml
[dependencies]
epd-engine = { git = "ssh://git@git.kebot.me/kebot/epd-rs.git" }
epd-hal = { git = "ssh://git@git.kebot.me/kebot/epd-rs.git" }
```

Implement `epd_engine::host::Host` for your device. `epd-daemon/src/tablet.rs` is the real one, `epd-sim/src/rust.rs` the simulated.
The panel's size and block sizes are the Go 10.3's; another device needs changes in `epd-hal`.

## Test it

The [Go 10.3 benchmark](benchmark/README.md) measures display update timing on the tablet. You can also analyze the saved runs offline.

```sh
cargo test                              # everything, about half a minute; needs a C compiler
EPD_ENGINE=c cargo test                 # the same stories through the C engine
sh epd-sim/tests/faults-rust.sh         # do the tests notice a broken engine? Names after it: only those
sh epd-daemon/build.sh OUT              # for the tablet; needs the Android NDK and the target aarch64-linux-android
```

## Where it comes from

`epdbridge/` holds BookedOS's C engine (from [bookedos-go7](https://github.com/bookedos/bookedos-go7), with the changes for the
Go 10.3). The simulator compares the Rust engine with it, and the daemon falls back to it.
The crates' history was taken over from there; commits before the workspace do not build by themselves, since that C code was
beside them.

## Licence

AGPL-3.0-only, see `LICENSE`. The lettering in `epdbridge/cleanbuild/charge_glyphs.h` is made from the font Inter, (c) 2020 The
Inter Project Authors, under `LICENSES/OFL-1.1.txt`.

# epd-rs

An E Ink display engine in Rust, and a simulator to test it without a device. It decides what goes to the panel, when, and with
which waveform: ink at once, scrolling fast, greys when the page rests. Runs on the Boox Go 10.3 (Gen 1) under
[BookedOS](https://bookedos.dev), for whose C engine it was written as a replacement.

[How Fast Ink works](docs/fast-ink.md) follows a stroke from the stylus to the panel and explains why Notes and third-party apps take different paths.

| Crate | What it is |
|---|---|
| [`epd-engine`](epd-engine/README.md) | The engine: the decisions. No system calls, no `unsafe`; the device is behind the trait `host::Host` |
| [`epd-linux`](epd-linux/README.md) | What any Linux or Android tablet has: pen and touch, the picture on the screen, the clock |
| [`epd-boox`](epd-boox/README.md) | BOOX's closed panel driver from Rust: send an update, what may be sent, read the frame counter; and `epdhw`, to try the panel by hand |
| [`epd-daemon`](epd-daemon/README.md) | The programs on the tablet: the engine's loop, and the helper that carries out E-Ink Settings' requests |
| [`epd-sim`](epd-sim/README.md) | A model of the panel and its driver, with recordings from the tablet, and `epdctl` to look inside a run |

It is built for this one panel; [docs/adr/0001](docs/adr/0001-one-panel-at-compile-time.md) says where each of its facts lives, and why.

How it is layered: the decisions are inside, with nothing of the device in them, and each layer depends only on the ones within it.

| Layer | Where | Depends on |
|---|---|---|
| Decisions: what to draw, when, with which waveform | `epd-engine` | nothing of ours |
| Decisions: what the system says, what to ask of it (`desk`, `feed`, `conf`, `ring`, `pad`, `window`, `pace`, `restart`, `helper` without `shell`) | `epd-daemon`'s library | `epd-engine` |
| The device: what any Linux or Android tablet has | `epd-linux` | nothing of ours |
| The device: the BOOX driver | `epd-boox` | `epd-engine`'s types, `epd-linux` |
| The programs that join them (`display`, `tablet`, `files`, `helper::shell`, `main`) | `epd-daemon` | all of the above |

The two inner layers are tested on any computer; the simulator stands in for the device to test the engine as a whole.

## Use it

```toml
[dependencies]
epd-engine = { git = "ssh://git@git.kebot.me/kebot/epd-rs.git" }
epd-linux = { git = "ssh://git@git.kebot.me/kebot/epd-rs.git" }
epd-boox = { git = "ssh://git@git.kebot.me/kebot/epd-rs.git" }
```

Implement `epd_engine::host::Host` for your device. `epd-daemon/src/tablet.rs` is the real one, `epd-sim/src/host.rs` the simulated.
The panel's size and block sizes are the Go 10.3's (`epd-engine/src/panel.rs`); another panel driver takes the place of `epd-boox`.

## Test it

The [Go 10.3 benchmark](benchmark/README.md) measures display update timing on the tablet. You can also analyze the saved runs offline.

```sh
cargo test                              # everything, about half a minute
sh epd-sim/tests/faults.sh         # do the tests notice a broken engine? Names after it: only those
sh epd-daemon/build.sh OUT              # for the tablet; needs the Android NDK and the target aarch64-linux-android
```

## Where it comes from

It replaces BookedOS's C engine (from [bookedos-go7](https://github.com/bookedos/bookedos-go7)) on the Go 10.3; the repo is all
Rust. The C engine was kept here as a reference until it was removed; it is in the history before that commit. The Palma still
runs it (see bookedos-palma). The crates' history was taken over from bookedos-go7; commits before the workspace do not build by
themselves, since the C code was beside them.

## Licence

AGPL-3.0-only, see `LICENSE`.

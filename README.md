# epd-rs

**A Rust E Ink display engine for the BOOX Go 10.3, with a simulator you can run on your laptop.**

`epd-rs` replaces the [BookedOS](https://bookedos.dev) C display engine on the Go 10.3 Gen 1. It decides which pixels to refresh, when to send them, and which waveform to use. It can show handwriting while an Android app is still drawing, then restore the page’s grays when the pen moves away.

On the same tablet, Rust cut the **median delay to the first update by 44%** compared with the optimized Go 10.3 C engine. The slowest of 15 Rust starts still beat the fastest of five C starts.

[Compare the engines](#rust-vs-optimized-c) · [Try the simulator](#try-the-simulator) · [Explore Adaptive Ink](docs/adaptive-ink-plan.md) · [Build for the tablet](#build-for-the-tablet)

## Rust vs optimized C

![First-update delay on the Go 10.3. All 15 Rust strokes fall between 97.5 and 114.4 ms. The five optimized C strokes span 119.4 to 463.5 ms.](docs/first-update.svg)

We drew the same five 700 ms horizontal lines in Pen Demo’s plain Android view using automated touchscreen swipes. The Rust build ran three rounds and the C build ran one. The chart shows every stroke in the [saved measurements](benchmark/results/strokes.csv).

| Go 10.3 measurement | Optimized C | Rust |
|---|---:|---:|
| First update after the app starts drawing, median | 189.9 ms | **105.7 ms** |
| First update, fastest to slowest | 119.4–463.5 ms | **97.5–114.4 ms** |
| Live updates per stroke, mean | 4.60 | **5.53** |
| Update covering the endpoint after the last app draw, median | **147.5 ms** | 204.2 ms |
| Full-mode updates | 0 | 0 |
| Failed submissions | 0 | 0 |

Rust started strokes more consistently and sent **20% more live updates per stroke**. C had the quicker median finish in this test. The sample is small, especially for C. These timings end at driver submission. Measuring when ink becomes visible on the physical panel requires an optical test.

Reproduce the comparison offline with Python 3.9 or newer. The [benchmark guide](benchmark/README.md) includes the build identities, timing definitions and tablet capture instructions.

```sh
python3 benchmark/bench.py benchmark/results/rust benchmark/results/optimized-c
```

## Handwriting that can catch up with the pen

The C port already supported Fast Ink in Notes and tracked the pen in third-party apps. The Rust engine builds on both paths and adds **Adaptive Ink** for apps that render their strokes late.

- **BookedOS Notes** tells the engine where the page is and which brush to use. The engine draws temporary ink directly into the active display buffer. A short prediction follows the pen, and Notes takes over with the finished stroke. [How Fast Ink works](docs/fast-ink.md)
- **Ordinary Android apps** draw their own ink. The engine watches 32 × 32 pixel tiles along the pen’s path and checks elsewhere for changes, including the far corner of a rectangle. It batches reads and refreshes the affected areas in grayscale after writing.
- **Adaptive Ink**, disabled by default, matches new ink to recent pen positions. If the pen has already turned a corner while the app is catching up, the engine can replay the actual bend. It estimates brush width, tracks pressure changes and repairs temporary marks as the app catches up.

### How fast can the first mark be?

In a separate Go 10.3 test using synthetic Wacom input, the opt-in fixed black pen preview brought median first-sample latency down to **21.6 ms**, compared with **85.4 ms** when waiting for evidence of app ink. During continuous writing, the observe-first mode was quicker at **23.8 ms** versus 27.5 ms. Both modes used about **2.1 MiB** of proportional memory in the display process.

This test compared two Rust modes, with 2,260 samples per mode. It timed pen input through driver return and checked for black pixels in the submitted buffer. Its numbers use different start and end points from the C comparison above.

**Choose observe-first for an unfamiliar app.** Fast start assumes a five-pixel black pen on white paper. It can briefly draw over a tap, selection or drag if the app has another tool selected. See the [device switches, measurements and limitations](docs/adaptive-ink-plan.md#device-trial).

## Try the simulator

With stable Rust on a 64-bit Mac or Linux machine, run these commands from the repository root. No tablet or Android SDK is needed.

```sh
cargo run -p epd-sim -- trial epd-sim/scenes/delayed-ink.toml
cargo run -p epd-sim -- view epd-sim/scenes/delayed-ink.toml /tmp/ink.html --ink predict12
```

Open `/tmp/ink.html` in a browser and pause around **320 ms**. Scrub through the stroke to compare the app’s image, what the driver believes it displayed, what reached the simulated glass, and the pixel differences. Click an update to see its region and why the engine sent it.

The first command runs the tablet engine against the simulated panel. With a 200 ms app delay, observe-first reconstruction cut median time to simulated glass from **403.7 to 199.2 ms** on the straight-line scene. All 227 sample centers appeared. The second command explores a simulator-only 12 ms prediction for third-party ink.

The simulator also lets you reproduce problems that are hard to catch by hand.

| Question | Scene |
|---|---|
| Does gray ink actually reach the panel when the driver reports success? | [Excalidraw line](epd-sim/scenes/excalidraw-line.toml) |
| Does the engine recover when the input queue drops pen events? | [Interrupted engine](epd-sim/scenes/engine-held-loses-events.toml) |
| Does the whole brush width arrive when pressure changes? | [Changing pressure](epd-sim/scenes/changing-pressure.toml) |
| What happens when the panel slows down at 5 °C? | [Cold room](epd-sim/scenes/cold-room.toml) |

[Write your own scene](epd-sim/README.md) or [try the browser drawing demo](benchmark/drawing/index.html). The simulator models panel timing and pixels. Physical ghosting, ink darkness and battery life still need a device.

## What the Rust rewrite changed

**One engine runs on both the simulator and the tablet.** The [`Host` trait](epd-engine/src/host.rs) supplies the clock, input, display buffers and driver calls. The engine forbids `unsafe` code and makes no system calls. Hardware access lives in separate crates, and the simulator can replay the same inputs deterministically.

**The display process can recover independently.** Android starts `epdbridge` with the existing BookedOS service arguments. A supervisor restarts a failed or unresponsive display process while the settings helper keeps running. Repeated failures trigger a cooldown.

| Crate | Responsibility |
|---|---|
| [`epd-engine`](epd-engine/README.md) | Stroke rendering, prediction, tile scheduling and waveform selection |
| [`epd-linux`](epd-linux/README.md) | Linux input events, screen buffers and clocks |
| [`epd-boox`](epd-boox/README.md) | BOOX panel driver interface, frame counters and the `epdhw` diagnostic tool |
| [`epd-daemon`](epd-daemon/README.md) | Android display loop, E-Ink Settings integration and supervision |
| [`epd-sim`](epd-sim/README.md) | Driver and panel models, tablet recordings, test scenes and the `epdctl` CLI |

Compare the [tablet host](epd-daemon/src/tablet.rs) with the [simulated host](epd-sim/src/host.rs). The architecture notes explain [why the panel geometry is fixed at compile time](docs/adr/0001-one-panel-at-compile-time.md) and [where the simulator differs from the daemon](docs/adr/0002-the-simulator-drives-the-engine.md).

## Build for the tablet

The Android build needs the Android NDK and the ARM64 Rust target. Set `NDK` if the SDK is outside the default macOS location. The [daemon guide](epd-daemon/README.md) covers testing the binary on a compatible BookedOS system.

```sh
rustup target add aarch64-linux-android
sh epd-daemon/build.sh out
```

To use the crates in another Rust project, add the dependencies you need to `Cargo.toml`.

```toml
[dependencies]
epd-engine = { git = "https://git.kebot.me/kebot/epd-rs.git" }
epd-linux = { git = "https://git.kebot.me/kebot/epd-rs.git" }
epd-boox = { git = "https://git.kebot.me/kebot/epd-rs.git" }
```

## Test and contribute

```sh
cargo test --workspace --locked
cargo run -p epd-sim -- test epd-sim/scenes
sh epd-sim/tests/faults.sh
```

The fault tests deliberately break engine behavior and check whether the suite catches it. If you find a rendering bug, a small scene showing the pen path, app timing and expected pixels makes a useful regression test.

The project grew out of [bookedos-go7](https://github.com/bookedos/bookedos-go7). The [C reference implementation](https://git.kebot.me/kebot/epd-rs/src/commit/996948da0551df7fcbf4800ac099ba8c7027cd96/epdbridge/cleanbuild) remains in Git history. Earlier commits imported from the original project may depend on files outside this workspace.

## License

[AGPL-3.0-only](LICENSE)

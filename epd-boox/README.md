# epd-boox: the Go 10.3's panel driver from Rust

BOOX's kernel driver is closed and stays. This is our side of it, in Rust instead of C: send an update, read the frame
counter. The picture on the screen is reached through `../epd-linux`; boxes, waveforms and requests are `../epd-engine`'s.

```rust
use epd_boox::{measure::measure, Display};
use epd_engine::{Rect, Request};

fn experiment(d: &mut dyn Display) -> epd_boox::Result<()> {
    let at = Rect { x: 1000, y: 800, w: 64, h: 64 };      // panel pixels
    d.picture(&mut |p| for x in 1000..1064 { p.set(x, 830, 0) })?;
    let m = measure(d, Request::fast(at))?;               // m.frames, m.call_ms, m.last_frame_ms
    Ok(())
}
```

The same function runs on `epd_boox::tablet::Tablet::drive()?` and on `epd_sim::display::SimDisplay::new(255)`.

| File | Holds |
|---|---|
| `src/lib.rs` | `Display`, the status line, errors. No system calls |
| `src/measure.rs` | One update and what the panel did for it |
| `src/tablet.rs` | The real panel: device check, lock, the screen and the driver together |
| `src/wire.rs` | The update as the driver takes it, and what may be sent. Its layout is checked while compiling |
| `src/ebc.rs` | The one call that sends, and the stop file |

`unsafe` is only in the last one.

## By hand, on the tablet

```sh
rustup target add aarch64-unknown-linux-musl            # once; no Android NDK
cargo build --release --target aarch64-unknown-linux-musl
adb push target/aarch64-unknown-linux-musl/release/epdhw /data/local/tmp/
```

`epdhw` alone lists its commands; it answers in JSON and needs root. `status` and `look` are safe beside the display engine.
`send` and `square` need `--go`, and are refused while the engine runs or `/data/local/tmp/panel.stop` exists.

Only waveforms 1, 2 and 4 and flags 0 can be sent: nothing else was seen working on this panel.

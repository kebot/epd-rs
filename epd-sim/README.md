# epd-sim

The Go 10.3's display engine on your computer. It runs the **real functions of `tools/epdbridge/cleanbuild/epdbridge.c`**, cut
out at build time, against a model of the closed panel driver and the panel. A test takes milliseconds and needs no tablet.

```sh
cd tools/epd-sim
cargo test                    # everything, about a second
cargo run -- test             # the scenes in scenes/
cargo run -- help             # epdctl: run, explain, render, view, replay, model
```

It needs Rust and a C compiler, on a 64-bit Mac or Linux.

## Write a test

A test tells a story: an app, a pen, time. Then it says what must be true. Positions are pixels on the page as you hold the
tablet, 1860 across and 2480 down.

```rust
use epd_sim::{at, App, Scene, Stroke};

Scene::new(App::dark_grey())                      // or plain(), ink_api(), excalidraw(), notes(); .shade(100), .tool(Tool::Rectangle)
    .named("my first test")
    .pen(Stroke::line(at(300, 500), at(1500, 1900)).over_ms(700))
    .wait_ms(300)
    .app_paints(at(200, 300), at(900, 800), 236)  // a menu opens
    .run()
    .expect()
    .complete()                                   // the glass shows the app's picture, greys too
    .no_flash()
    .pen_median_under_ms(90.0);
```

Or without Rust, as a file in `scenes/`; `cargo test` picks it up by itself:

```toml
about = "What this guards against."
app = "excalidraw"          # plain, ink_api, dark_grey, notes; also: tool, shade, delay_ms, celsius, set = { go103_flight_ms = 30 }

[[do]]
stroke = { through = [[300, 500], [1500, 1900]], ms = 700 }
[[do]]
wait_ms = 300               # also: scribble, dot, app_paints, engine_held_ms

[expect]
complete = true             # also: no_flash, all_pen_sent, ink_missing, updates_at_most,
pen_p90_under_ms = 95       #       pen_median_under_ms, pen_max_under_ms
```

When a test fails it prints the story of the worst spot (every update that touched it, and why it was sent) and leaves
pictures of the app, the glass and the difference in `target/failed/`. To look closer:

```sh
cargo run -- explain scenes/x.toml 850 1100
cargo run -- view scenes/x.toml /tmp/x.html      # step through it in a browser
cargo run -- test --set go103_flight_ms=60       # another setting
```

A good test fails when the engine is wrong. `sh tests/faults.sh` breaks the engine in fifteen ways and expects the suite to
notice each one; add a line there for a new rule.

## For agents

- `epdctl` writes JSON to stdout and words to stderr (`explain` writes words). Exit 0 good, 1 a check failed, 2 wrong use.
- Runs share no state and are repeatable: the same input gives the same updates.
- After changing the pen path in `epdbridge.c`: `cargo test`, then `sh tests/faults.sh`.
- A build error "... is not in epdbridge.c any more" means something was renamed: change `VARS` or `FUNCS` in `build.rs`.
- Test another engine: `EPD_ENGINE_C=/path/epdbridge.c CARGO_TARGET_DIR=/path/t cargo test`.

## How far to trust it

`cargo run -- model` lists every rule of the driver model and whether it was measured, reported, assumed or is open.

- **Checked:** the delay from pen to update, replayed from ten recordings, has its median within 10 ms of the tablet's,
  with nothing fitted to them. Earlier engines fail here with the faults they had on the tablet: missing greys, then the
  whole-screen flash, then neither.
- **Not known:** two measured driver effects have no explanation yet (`same-twice`, `many-boxes`). Ghosting and how black the
  ink is cannot be seen here at all. A change that passes here still needs a look at the tablet.
- **Covered:** the pen in apps that draw their own ink and the redraw after it; our own Notes, where the engine draws the ink
  (black pen on a white page). **Stand-ins**, not the engine's code: the main
  loop's order and the quality pass at rest (`csrc/shim.c` marks them). **Not covered yet:** Notes' other
  brushes, eraser and dark page, scrolling by finger, page turns, sleep, wake, the dark theme.

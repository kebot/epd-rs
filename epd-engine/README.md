# epd-engine

The Go 10.3's display engine in Rust: what goes to the E Ink panel, when, and how. It replaced the C engine
BookedOS had there. A library without system calls and without `unsafe`:
everything outside is behind `host::Host` (clock, pen events, the buffer on the screen, one call to send an update).

| module | what it does |
|---|---|
| `engine` | one `pass` per turn of the loop; who goes first |
| `pen` | kernel events to landings, points and lifts; makes up for events the kernel lost |
| `ink` | the ink the engine draws itself in our own apps, with a short tail ahead of the pen |
| `follow` | the pen in apps that draw their own ink |
| `trail` | the tiles the pen passed, looked at with every picture until the app's ink is there |
| `tiles` | which 32-pixel tiles go now, in how few sends |
| `touch` | the finger: down, moving, a tap |
| `refresh` | everything that is not ink: in greys once it is still, fast while it moves or keys are typed; clean, Quick Panel |
| `ask` | what our own apps ask for: a finished page, a box to be cleaned |
| `asleep` | the sleep picture, and the black pictures after a wake |
| `redraw` | strokes sent in black and white get their greys once the pen has gone |
| `watch` | what changed on the screen |
| `area`, `timing` | boxes and grids; how long the panel takes |
| `panel` | the panel's size, boxes, waveforms, a request, the picture: shared with the crates around it |
| `host` | what the engine needs from outside; `send_prepared` |

    cargo test                                        # the modules
    cargo test --manifest-path ../epd-sim/Cargo.toml  # the whole engine on a simulated panel
    sh ../epd-sim/tests/faults.sh                # do the tests notice a broken engine?

`../epd-sim/tests/everyday.rs` runs stories made up by chance through this engine (`STORIES=2000` for more, `SEED=38` for one).

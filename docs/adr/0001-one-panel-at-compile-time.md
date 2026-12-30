# One panel, known when the programs are built

The engine, the driver and the daemon are built for the BOOX Go 10.3 only. Its facts are named constants, each in the one place that uses it:

| Fact | Where |
|---|---|
| Panel size, 2480×1860 | `epd-engine/src/panel.rs` (`W`, `H`) |
| Frames each wave takes, by temperature | `epd-engine/src/timing.rs` |
| Model name, driver status file, the screen's spare pixels | `epd-boox/src/tablet.rs` |
| The waves and flags the driver accepts | `epd-boox/src/wire.rs` (`make_safe`) |
| How the screen is held against the panel | `epd-daemon/src/lib.rs` (`on_panel`) |
| Sleep pictures, battery, touch chip, backlight paths | `epd-daemon/src/tablet.rs`, `epd-daemon/src/helper/shell.rs` |

We do not pass a runtime `Panel` or device `Profile` around. With one device there is nothing to vary across that seam. It would put about a hundred sites behind a parameter that never changes, and turn the fixed arrays in `tiles.rs` and `watch.rs` into `Vec`s for nothing.

When a second panel comes (the Palma, 1648×824), that is the time to add the seam. Start from the table above, and make the simulator run both sizes before any device does.

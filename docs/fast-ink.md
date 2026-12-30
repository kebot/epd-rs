# Fast Ink on the Go 10.3

When you write in BookedOS Notes, the Rust display engine draws a temporary stroke directly into the buffer the panel driver will read. Notes processes the same pen movement through Android and draws the lasting stroke. The first update can leave the engine before Notes finishes a frame.

In a browser running Excalidraw, the same pen movement could draw a line, move a shape or select text. The engine follows the pen and looks for pixels the browser has drawn. It can speed up the refresh, but it has to wait for those pixels.

| | Notes with a writing area | An app that draws its own ink |
|---|---|---|
| Who draws the first mark? | The engine, using the app's brush settings | The app |
| What triggers a fast update? | A pen sample changes the engine's ink mask | A new picture changes pixels along the pen's path |
| Can the engine predict the next mark? | Yes, for a moving pen | No |
| Who owns the saved stroke and undo history? | The app | The app |

See the [adaptive ink simulator experiment](adaptive-ink-plan.md) for measurements and a replay of temporary ink in a delayed third-party app.

## Follow one stroke in Notes

1. **The app announces its writing area.** The daemon reads `pad_rect` for the foreground app. The engine reads the Wacom digitizer's Linux input events directly, including position, pressure, contact and lift.
2. **The engine draws the first mark.** When a point enters the writing area, the engine starts drawing that stroke into a temporary mask. It tries to send the first mark immediately, without waiting to finish processing the other queued samples. Later points are joined with a round brush at quarter-pixel precision.
3. **Only the affected area needs a fast refresh.** The engine marks 32 × 32 pixel tiles, groups them into rectangles and stamps its mask into the active buffer just before each update. This lets the stroke survive Android switching to a different buffer between updates.
4. **A short prediction follows the direction of travel.** The engine estimates velocity from two distinct positions. At 1,000 pixels per second, the default 12 ms prediction adds about 12 pixels. The extension is capped at 18 pixels. The engine skips prediction for slow movement, unreliable sample timing or an endpoint outside the writing area. It removes the previous prediction as real points arrive.
5. **The app takes over.** On lift, the engine retracts the prediction and tries to send pending ink. Notes draws the finished stroke. The engine clears its temporary mask when the page settles or the app supplies a whole-page update. For erasing, the app supplies the changed pixels.

The main implementation is in [pen.rs](../epd-engine/src/pen.rs), [ink.rs](../epd-engine/src/ink.rs), [tiles.rs](../epd-engine/src/tiles.rs) and [engine.rs](../epd-engine/src/engine.rs).

## How an app declares its writing area

The daemon checks `/data/user_de/0/<package>/files/pad_rect`. The app keeps this file fresh while the page is active. The daemon ignores files older than 30 seconds. The [parser](../epd-daemon/src/pad.rs) accepts whitespace-separated integers in portrait screen coordinates.

```text
left top right bottom [half_width pressure [light_tone firm_tone [white]]]
```

For example, this leaves the top 100 pixels for a toolbar and uses a pressure-sensitive black brush with a maximum half-width of three pixels.

```text
0 100 1860 2480 3 1 255 255 0
```

Half-width ranges from 1 to 12 pixels. A nonzero pressure flag varies width with pressure. The tone values range from 1 to 255 and control darkness at light and firm pressure. A nonzero final flag selects white ink.

The rectangle controls when a stroke starts using Fast Ink. Once a point enters it, the engine can continue drawing that stroke across the edge until lift. The prediction checks its endpoint separately. Apps should account for this when placing controls next to the canvas.

## How the engine follows third-party ink

For eligible foreground apps, [follow.rs](../epd-engine/src/follow.rs) tracks where the pen has been. [trail.rs](../epd-engine/src/trail.rs) checks those regions as new pictures arrive, including ink the app draws after lift. The engine also checks the rest of the screen in parts to catch changes such as the far corner of a rectangle. A fast black-and-white update can show the change first. [redraw.rs](../epd-engine/src/redraw.rs) restores grayscale after the pen has gone away.

## Try it in the simulator

Run these commands from the repository root. The first two use the same [Notes handwriting scene](../epd-sim/scenes/notes-handwriting.toml). The third creates a browser replay with the app, driver, simulated panel and pixel differences side by side.

```sh
cargo run -p epd-sim -- run epd-sim/scenes/notes-handwriting.toml
cargo run -p epd-sim -- run epd-sim/scenes/notes-handwriting.toml --set predict_ms=0
cargo run -p epd-sim -- view epd-sim/scenes/notes-handwriting.toml /tmp/notes.html
```

| Prediction | Predicted extensions | Median | P90 | Maximum | Unsent samples |
|---|---:|---:|---:|---:|---:|
| 12 ms | 434 | 8.9 ms | 21.3 ms | 21.3 ms | 0 |
| Off | 0 | 12.0 ms | 21.3 ms | 24.4 ms | 0 |

The [simulator](../epd-sim/src/scene.rs) measures from each pen sample to the return of an update call that could carry its ink. A predicted mark can already cover the sample's position. These numbers describe this scene and do not tell us when the physical ink became visible. Check `unsent` alongside the percentiles because samples without a matching update are excluded from them.

The [tablet benchmark](../benchmark/README.md) uses synthetic touchscreen swipes and starts its clock at an app draw. It exercises a different path. To test Fast Ink on hardware, use the physical stylus in an app with an active writing area.

## Timing controls

| Setting | Default | Effect |
|---|---:|---|
| `predict_ms` | 12 | How far ahead to extend built-in ink. Zero disables prediction. |
| `ink_min_ms` | 11 | Minimum time between batches of ink updates. |
| `go103_flight_ms` | 12 | How long recently sent tiles are held before reuse on the fast path. |
| `pen_eager` | 1 | Enables following the pen in eligible apps that draw their own ink. |
| `pen_idle_full_ms` | 1500 | Delay before redrawing third-party strokes after the pen goes away. |

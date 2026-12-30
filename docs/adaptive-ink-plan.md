# Adaptive ink for third-party apps

**Status — disabled by default, with optional per-app or global trials.** The simulator can replay the delayed part of a stroke before an Android app renders it. A 200 ms delay on a straight line gave a median of 198.6 ms to simulated glass, down from 403.7 ms. The tradeoffs were a larger update area, a slow first mark and an ambiguous rectangle gesture. The tablet tables use driver-return timings. All glass timings are simulated. [Fast Ink and eager ink](fast-ink.md) remain the default on the tablet.

## Device trial

The daemon reads `debug.epd.adaptive_ink` about every 100 ms. Use `adb shell setprop debug.epd.adaptive_ink all` for the global fast-start experiment, `auto` for global observation first, or `0` to disable the trial. A service restart is unnecessary. The property resets at reboot. Check `adaptive_mode` in the daemon's `pen_stats` after switching apps.

Both global modes follow the existing eager-ink eligibility rules. The tablet must be awake and unlocked. Night mode, the launcher, E-Ink Settings, Notes, Reader and apps declaring their own writing pad keep their usual paths. The engine honours the `pen_eager` switch. No trial mode extrapolates beyond the physical pen.

| Android property | Simulator setting | Behavior |
|---|---|---|
| Unset or `0` | `adaptive_trial=0` | Existing eager ink |
| `1` for Pen Demo, `auto` globally | `adaptive_trial=1` | Observe first. Wait for black pixels before reconstructing a stroke. |
| `plain-black-pen` for Pen Demo, `all` globally | `adaptive_trial=2` | Fast start assumes a five-pixel black pen on blank white paper. |

**Global fast start can leave temporary black marks during taps, selection, scrolling, erasing or dragging.** The engine cannot read the selected tool. It skips the top 160 pixels in portrait, which matches the Pen Demo toolbar. Other apps have different layouts. Switch to `auto` to wait for ink before reconstructing. The benchmark below used Pen Demo in plain Android mode with Rectangle off.

Fast start uses recorded positions during the first 75 ms. It allows up to three preview submissions, at least 30 ms of input apart, limited to 160 pixels of movement. For up to 120 ms it can also carry a matching pen path through an app submission so that an older frame does not erase the preview. It then uses observed evidence. The [device path](../epd-engine/src/trial.rs) uses the engine's prepare/send/undo code. `adaptive_sends` in the daemon's `pen_stats` counts stable accepted submissions using a trial mask.

Compare all three paths on the simulated host from the repository root.

```sh
cargo run -p epd-sim -- trial epd-sim/scenes/delayed-ink.toml
cargo run -p epd-sim -- trial epd-sim/scenes/changing-pressure.toml
cargo test -p epd-sim --test device_trial
```

The `trial` command scores the real engine path. Its `device_added_pixels` counts black pixels copied over white app pixels in pen updates, including repeat copies. `nib_ms` measures when the entire reference brush disc at a sample is black. Compare its sample count with `glass_ms` to catch incomplete strokes. The scorer sees the synthetic reference brush, never the estimator. This check is for additive black ink. A deliberate test with a one-pixel brush verifies that the scorer detects a too-wide preview even when final cleanup succeeds.

## Latest tablet measurements

The starting build here is the **previous optimized candidate**, distinct from the original build installed on the tablet. Each column covers ten synthetic 700 ms horizontal strokes in Pen Demo, 2,260 matched Wacom samples, with pressure held constant. Times run from the input event to successful driver return after a black pixel was observed at the sampled centre. Calls that changed buffers were excluded. The measurement builds disabled per-row logging in every mode.

| Metric | Previous candidate | Observe first | Plain black pen |
|---|---:|---:|---:|
| First sample, median | 100.73 ms | 85.44 ms | 21.59 ms |
| All samples, median | 25.56 ms | 26.07 ms | 27.39 ms |
| All samples, P90 | 54.51 ms | 52.46 ms | 47.77 ms |
| After 150 ms, median | 23.98 ms | 23.83 ms | 27.46 ms |
| Last sample, median | 25.17 ms | 24.87 ms | 28.10 ms |
| Last sample, worst of ten | 53.63 ms | 40.12 ms | 97.35 ms |
| CPU while writing, one core | 46.42% | 44.44% | 47.73% |
| Median PSS, KiB | 2,108.5 | 2,110.5 | 2,106.5 |

The first two builds ran in reverse-order pairs. The final fast-start revision ran in two later rounds after adjusting preview pacing. The display process was sampled separately from the input generator. CPU uses scheduler runtime during the middle of the stroke. PSS apportions shared pages. Small differences can be noise. The input-to-driver clock does not measure optical response, ghosting or battery drain. The previous binary and its property were restored after testing.

## Width and timing checks

The observer checks that a round nib fits the actual dark pixels before accepting a diagonal width. It can reuse a stable width at a previously observed pressure. A large drop into an unobserved pressure range gets a narrower temporary core. In the 100 ms alternating-pressure scene the device path's whole-nib median fell from 227.3 to 201.7 ms. The centre median stayed at 200.6 ms. The peak extra visible pixel count fell from 700 to zero. On the 200 ms scribble the peak fell from 623 to zero. These results concern synthetic strokes, with separate tests for wrong widths and ambiguous tools.

A short tap can leave one white location to check on the first new buffer after lift. This signal can advance redraw detection but cannot trigger drawing. A stale or changed buffer must be revalidated. Confirmed reconstruction expires after 75 ms without progress. A swapped submission keeps an eligible lifted tail pending. If a box limit clips a verified stroke ending, one additional fast submission may finish up to 128 pixels of known motion within the existing lift window.

## Bounded reads and repairs on the device path

The tablet observer now checks for an app mark appearing at a previously white pen position. If the buffer stayed the same, this can start the redraw gate even when the sparse tile scan missed the change. The engine still waits for the next quiet turn. In the 34 ms line with an already finished buffer (`drawing_ms = 0`), first-sample glass time fell from 230.0 to 214.0 ms. With the usual 3.5 ms drawing time it stayed at 217.5 ms.

Ordinary strokes use one buffer read. If the rectangle around the pending path exceeds 65,536 pixels, the engine checks the new points for white paper separately and examines up to 24 samples at the confirmed end. It stops extending an update at the last segment that fits. The temporary mask uses one bit per pixel of its own bounding box, up to 8 KiB. Repairs cover the temporary pixels touched in each 256-row band. Adjacent repairs can share a submission when their combined rectangle adds at most 25% extra area.

The [device-path tests](../epd-sim/tests/device_trial.rs) exercise this with the simulated host. A 700 ms diagonal from `(350,650)` to `(1450,1200)` with 200 ms app delay and 3.5 ms drawing time used to exceed the limit and stop reconstruction. Median simulated glass latency fell from 404.2 to 229.2 ms and P90 fell from 415.8 to 362.8 ms. Completing the clipped tail reduced the final sample from 411.8 to 198.8 ms. This costs about 49% more total submitted area and six more submissions on that scene. For the straight line at the same delay, median glass latency stayed at 199.2 ms while total area fell from 836,352 to 765,474 pixels. Area sums count overlapping requests repeatedly.

## Earlier tablet comparison

On the Go 10.3, the installed trial (before early recognition and lift retention) and the previous optimized candidate ran in the order candidate, installed, installed, candidate. Each round drew five 700 ms horizontal lines in Pen Demo with synthetic Wacom events. Both temporary measurement builds checked black pixels at the sample centre immediately before submission. The timings below end at the first successful driver return with a stable buffer. They include all 2,260 samples per build. They do not measure physical ink movement.

| Pen sample to driver return | Installed trial | Candidate |
|---|---:|---:|
| Median | 30.54 ms | 28.98 ms |
| P90 | 94.84 ms | 71.53 ms |
| First sample, median | 92.87 ms | 81.63 ms |
| Last sample, median | 86.36 ms | 20.27 ms |
| Last sample, worst of ten | 119.69 ms | 123.38 ms |
| Pen submissions | 238 | 250 |

There were no dropped pen events or refused submissions in the four completed rounds. Ten stroke endings per build is a small sample. The improvement includes early recognition, retaining the final known segment, and the bounded reads and repairs above. This comparison does not isolate a single change. Forward extrapolation was off. The simulator comparisons above used the more recent code just before the bounded-read changes as their starting point.

A discarded prototype split the buffer read whenever the path exceeded 24 samples. On the tablet, a buffer swap during the extra read could abort reconstruction for the rest of the stroke. The revised path splits only oversized reads and invalidates the width evidence on a swap while retaining the path.

## Run the experiment

From the repository root, compare all six modes on the same inputs and generate two standalone HTML replays.

```sh
cargo run -p epd-sim -- adaptive epd-sim/scenes/delayed-ink.toml
cargo run -p epd-sim -- adaptive epd-sim/scenes/changing-pressure.toml
cargo run -p epd-sim -- view epd-sim/scenes/delayed-ink.toml /tmp/ink.html --ink predict12
cargo run -p epd-sim -- view epd-sim/scenes/changing-pressure.toml /tmp/pressure.html --ink pressure
```

Open the HTML files in a browser. Pause near 320 ms in the delayed line. The ring marks the pen. The blue dot marks the last confirmed sample when the overlay was sent. The blue line follows real pen positions and the orange tip extends beyond them. Compare those marks with the app, driver and glass above. The difference image compares the glass to the delayed app, so blue pixels there can be perfectly valid handwriting.

`adaptive` prints JSON. `view` and `render` accept the following `--ink` choices. Leaving the option out keeps the original simulator behavior.

| Mode | What changes |
|---|---|
| `baseline` | Record coverage while the engine follows the app's own ink. |
| `observe` | Estimate progress and brush width. Tests require identical updates, counters, sample timings and final glass to baseline. |
| `reconstruct` | Draw from the last confirmed sample through the known pen history using the last measured width. |
| `pressure` | Use widths previously observed at similar pressures, falling back to the last measured width. |
| `predict6`, `predict12` | Extend reconstruction by up to 6 or 12 ms, capped at 18 pixels. These runs isolate forward prediction from pressure learning. |

## What improved

The [delayed line](../epd-sim/scenes/delayed-ink.toml) runs from `(350, 650)` to `(1450, 650)` in 700 ms on white paper. Each run has 227 samples. The bend turns 90 degrees halfway through the same distance. The model presents at most one new picture every 25 ms and takes time to fill a new buffer. The configured delay is only part of the wait.

The table measures **pen sample to first black pixel at the sample centre on simulated glass**, in milliseconds. It includes the first samples while the observer waits for evidence. First candidate is measured from pen down.

| Shape | App delay | First candidate | Baseline median | Reconstructed median | Baseline P90 | Reconstructed P90 |
|---|---:|---:|---:|---:|---:|---:|
| Line | 34 | 62.5 | 237.1 | 193.9 | 248.2 | 204.4 |
| Bend | 34 | 62.5 | 237.1 | 193.9 | 248.2 | 204.4 |
| Line | 100 | 128.5 | 303.6 | 195.4 | 314.2 | 259.2 |
| Bend | 100 | 128.5 | 303.5 | 195.4 | 314.2 | 259.2 |
| Line | 200 | 228.5 | 403.7 | 198.6 | 415.4 | 359.4 |
| Bend | 200 | 228.5 | 403.7 | 198.6 | 415.4 | 359.4 |

On the 200 ms line, reconstruction got 222 of 227 samples into the driver copy before the app drew them. All six fixed-width comparisons ended with matching images, no missed samples, no full flashes and no observed extra pixels outside the reference stroke during reconstruction.

| 200 ms line | Glass median | Glass P90 | Maximum | Submissions | Sum of submitted areas, px |
|---|---:|---:|---:|---:|---:|
| Baseline | 403.7 | 415.4 | 423.3 | 33 | 413,696 |
| Reconstruction | 198.6 | 359.4 | 405.6 | 34 | 763,383 |
| Prediction 6 ms | 192.9 | 359.4 | 405.6 | 34 | 773,367 |
| Prediction 12 ms | 187.2 | 359.4 | 405.6 | 34 | 783,543 |

Reconstruction increased total submitted area by 85% over eager ink. Overlapping rectangles count each time. This is a workload measure. The simulator charges its usual driver call and panel timing. Recognition, mask construction and extra memory traffic have no simulated CPU cost. A real device may see smaller gains.

### Earlier recognition and faster stroke endings

On the same 200 ms line, the previous 12 ms predictor first recognized ink at 253.5 ms. Bounded early reconstruction moved that decision to 228.5 ms. The first visible mark still takes 383.7 ms. The improvement is concentrated at the end of the stroke. The last sample fell from 411.1 to 186.1 ms, P90 from 374.9 to 359.4 ms, and the median from 187.4 to 187.2 ms. The update count stayed at 34 and submitted area grew by 2.3%. The JSON fields `first_sample_glass_ms` and `last_sample_glass_ms` time the first and last sample of the whole run.

The [tablet-path regression](../epd-sim/tests/prediction_speed.rs) also exercises reconstruction through the engine's prepare/send/undo path on the simulated host. On the 200 ms straight line its P90 went from 387.3 to 359.4 ms. Its median went from 200.3 to 199.2 ms. On the bend the median went from 200.7 to 201.3 ms. No new build was installed for these tests.

An experimental 18 ms lead capped at 28 pixels made the straight line faster but left 45 extra visible pixels on the 34 ms line and raised peak error on a short stroke from 75 to 115 pixels. We kept the 18-pixel cap.

## How the experiment works

1. **Observe.** The [observer](../epd-engine/src/adaptive.rs) receives timestamped pen positions and pressure, plus the active buffer at the start of an engine pass. It checks that previously white centres turn black in order. It estimates width from perpendicular cross-sections. A first picture can qualify with at least three consistent widths from 2 to 7 pixels, an unbroken centreline spanning at least 16 pixels and forward movement. This permits replay of at most 50 ms and 64 pixels of known motion. Extrapolation waits for a second consistent advance. It keeps at most 256 path samples. A sparse background check looks for page changes away from the pen. Losing input, leaving the app or seeing old ink can stop recognition.
2. **Reconstruct.** Suppose the pen reaches x = 180 at 80 ms, but the latest black pixel corresponds to x = 120 at 20 ms. The [overlay](../epd-sim/src/adaptive/overlay.rs) can replay those 60 ms from actual samples, including bends. It expands an existing pen update to include the temporary stroke and the previous footprint. It declines gaps over 350 ms, paths over 600 pixels, jumps over 32 pixels and expanded boxes over 262,144 pixels.
3. **Copy and correct.** The simulator composites a mask during the [driver copy](../epd-sim/src/world.rs). It leaves the app buffers untouched, so the observer cannot learn from its own marks. A buffer swap bypasses the mask. Only an accepted copy retires the previous footprint. After lift, a confirmed stroke with consistent width can finish in one ordinary pen update within 40 ms, using recorded points only. A new stroke, input loss or app switch invalidates it. The last footprint is refreshed from the current buffer after 350 ms, or sooner on cancellation. A refused or swapped repair remains pending.
4. **Learn pressure.** The digitizer supplies pressure. The observer groups the historical samples into eight pressure ranges and uses a width after three consistent observations in that range. Lift resets the mapping. `pressure = "alternating"` switches between three- and seven-pixel strokes. `pressure = "ramp"` raises pressure progressively. Rust scenes can supply their own input and width functions through `Scene::pressure`.
5. **Predict.** The last samples give a short velocity estimate. A reversal, stale samples, negligible movement or an endpoint outside the panel suppresses the extension. Later submissions redraw the old footprint from the latest picture and current mask.

## What can go wrong

**Tool ambiguity.** A diagonal drag produced candidates for freehand and none for the rectangle. A horizontal drag produced identical evidence for a line and a zero-height rectangle. The opted-in drawing experiment activated on that rectangle. The regression test records this false activation explicitly. Automatic use in arbitrary apps remains unsafe without a reliable indication of drawing intent.

**Wrong brush width.** On the [alternating pressure scene](../epd-sim/scenes/changing-pressure.toml), pressure learning reduced accumulated excess ink from about 427,203 to 381,104 pixel-ms. Both modes peaked at 1,364 extra visible pixels. Twelve milliseconds of prediction increased the total to 472,853 pixel-ms. A correct final image can hide a distracting temporary error. Keep these features independently switchable.

**Limits of scoring.** Only the scorer receives the synthetic brush curve and reference path. It builds the reference incrementally from samples received so far. `outside_reference` counts temporary mask pixels beyond that reference at copy time, including repeated copies. `peak_visible_error` and `error_pixel_ms` track excess black pixels from those candidates at each panel landing and pen event, including marks erased during a long engine call. They do not score thin ink or physical ghosting. The reference targets additive black ink on white. For erasing, moving objects and changing pages, check fallback behavior and the final image separately.

`app_ms`, `copy_ms` and `glass_ms` report the first black centre pixel at each stage. `already_dark` samples are ambiguous and excluded. `missing_samples` counts eligible samples still without a glass match. The existing `pen_ms_*` values use an update call that could carry app ink and can miss improvements before the app draws. The [tablet benchmark](../benchmark/README.md) starts at an app draw and uses touchscreen input, so it measures a different path.

## Regression checks

```sh
cargo test -p epd-sim --test adaptive_ink --test reconstruction --test prediction_speed -- --nocapture --test-threads=1
cargo run -p epd-sim -- test epd-sim/scenes
cargo test
```

The [observer tests](../epd-sim/tests/adaptive_ink.rs) check progress, width, pre-existing ink and baseline parity. The [drawing tests](../epd-sim/tests/reconstruction.rs) cover input loss, app switches, a stalled app, disappearing marks, a menu, brush changes, drags, rectangles, erasing, scrolling, dots, crossings, reversals, a circle, delayed final frames and Notes. They vary copy timing across the start, middle and end of the call at 12 and 30 °C. The held-out `plain-quick` timing replay checks final glass parity. A recording of timing cannot establish the real brush shape.

Before wider use beyond Pen Demo, resolve tool intent and measure correction cost on hardware. Physical pen-to-visible latency and ghosting still require a tablet and visual measurement. This experiment installs nothing on the device.

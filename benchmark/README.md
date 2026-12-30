# Go 10.3 display benchmark

Pen Demo draws five horizontal lines on the tablet. The benchmark measures how long the engine takes to submit updates covering the start and end of each line. It uses Android touchscreen swipes. Physical stylus latency, visible ink, ghosting and display quality need separate tests.

## Recorded results

These runs used the same Go 10.3 Gen 1, Pen Demo in plain Android mode and 700 ms swipes. Rust submitted the first update sooner and more consistently. The optimized C build had a shorter median delay after the last draw. Its single round makes that comparison preliminary.

| Metric | Rust | Optimized C (Go 10.3 port) |
|---|---:|---:|
| Rounds / strokes | 3 / 15 | 1 / 5 |
| Initial delay, median | 105.7 ms | 189.9 ms |
| Initial delay, min–max | 97.5–114.4 ms | 119.4–463.5 ms |
| Completion delay, median | 204.2 ms | 147.5 ms |
| Completion delay, min–max | 109.7–224.0 ms | 65.9–217.4 ms |
| Updates during drawing, median per stroke | 4 | 4 |
| Live updates per stroke, mean | 5.53 | 4.60 |
| Total submissions | 98 | 30 |
| Full-mode updates / failed submissions | 0 / 0 | 0 / 0 |

[Per-stroke CSV](results/strokes.csv) · [Rust inputs](results/rust/) · [Optimized C inputs](results/optimized-c/)

The Rust image was already installed. Its binary SHA-256 was `c7d117195da424093dcb1e9698ee45b42f5300efcb8f51b08fb6cdb24a028d4f`. The optimized C build used BookedOS `port-go103` at `489324c` with the C driver. Its SHA-256 was `1d05856b1fbf6f42b703293b85ed62e8e36666029194e44440a1f3d85b090eb6`.

## Reproduce the table offline

Run from the repository root with Python 3.9 or newer. The script uses the standard library. Only `--capture` talks to a device.

```sh
python3 benchmark/bench.py benchmark/results/rust benchmark/results/optimized-c --csv /tmp/strokes.csv
diff -u benchmark/results/strokes.csv /tmp/strokes.csv
```

## Run on a tablet

1. Connect the Go 10.3 over USB with debugging authorized. Use a BookedOS build that supports `adb root`, runs `go103-epd` and honors `send_trace=1`. The runner measures the currently installed engine. It leaves the engine and its mounts alone.
2. Install `com.bookedos.pendemo` if missing. The commands below assume a sibling checkout of the BookedOS `port-go103` branch, an Android SDK and a JDK. Skip the build and install if `adb shell pm path com.bookedos.pendemo` already prints the APK path.

```sh
adb devices -l
# If several devices are connected, set ANDROID_SERIAL to the tablet serial first.
adb shell pm path com.bookedos.pendemo
(cd ../bookedos-go7/tools/pendemo && ./gradlew assembleDebug)
adb install -r ../bookedos-go7/tools/pendemo/app/build/outputs/apk/debug/app-debug.apk
```

3. Unlock the tablet in portrait at 1860 × 2480. Use **Drawing with: plain Android** and **Rectangle: off** if Pen Demo is already open. **The runner clears the Pen Demo canvas before each round.** Leave the tablet untouched for about a minute. It stays in Pen Demo afterward.

```sh
out="target/benchmark/$(date +%Y%m%d-%H%M%S)"
python3 benchmark/bench.py --capture "$out" --rounds 3 --csv "$out/strokes.csv"
python3 benchmark/bench.py benchmark/results/rust "$out"
```

Use a new directory for every capture. For a quick check, use `--rounds 1`. For comparisons, use the same number of rounds, app settings, display profile and similar temperature. `device.txt` records the installed binary hash and battery temperature in tenths of a degree Celsius. Local runs under `target/` are ignored by Git.

## What the numbers mean

Each round uses `adb shell input touchscreen swipe 350 Y 1450 Y 700` at Y = 650, 950, 1250, 1550 and 1850, with a one-second pause after each line. The runner saves Pen Demo draw times in milliseconds (`.draw`) and the engine's submission records (`.send`). The saved inputs omit unrelated log entries. Both clocks are monotonic.

- A gap over 500 ms between app draws starts another stroke. Each round must contain five strokes.
- The analyzer checks successful update rectangles within 1,700 ms of each first draw. In panel coordinates the start and end are `(Y, 1510)` and `(Y, 410)`. A rectangle covering a point tells us when the engine submitted that area. The panel may show it later.
- **Initial delay** runs from the first draw to the first submission covering the start. **Completion delay** runs from the last draw to the next submission covering the end. Missing matches fail the analysis.
- **Updates during drawing** counts successful submissions crossing that stroke's row between the first and last draw. **Live updates per stroke** divides all successful `live` submissions in the capture by stroke count, including those after the last draw.
- Each `.send` row contains seconds, marker, reason, waveform, full flag, left, top, width, height, result and frame counter. A nonzero result counts as a failure. Rust records `-1` for the counter.

## Tracing and recovery

The runner temporarily enables root ADB when needed. It refuses to overwrite `/data/local/onyx/epd.override`. It removes its temporary override after each round, preserves earlier entries in `/data/local/tmp/epd-sends.log` and returns ADB to its original privilege level on normal exit. If USB disconnects mid-run, check the override before retrying. Remove it only if it is the benchmark's temporary `send_trace=1` file. Run `adb unroot` if ADB started unprivileged and was left rooted.

If a round fails, check the foreground app, orientation, service and trace settings. Keep the failed directory for diagnosis and retry in a fresh directory. An advancing frame counter or successful submission alone cannot confirm that the screen looks correct.

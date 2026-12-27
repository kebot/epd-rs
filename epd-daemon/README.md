# epd-daemon: the display engine as a program

`epdbridge` on the Go 10.3, in Rust. Started by init with the arguments the C engine had, it looks after two programs:

| Program | What it does |
|---|---|
| `epdbridge --display` | everything that is drawn: the engine (`../epd-engine`) on the real panel (`../epd-hal`) |
| `epdbridge-c --helper` | the C engine's other jobs: the Quick Panel's tiles, status icons, launches, restarts, the `state` file, the touch chip after a wake. It never opens the panel |

An engine that ends is started again after a second. One that is silent for 10 s is stopped and started again. After three failures within a
minute the whole C engine (`epdbridge-c`, the same file) takes over, until the next restart.

    sh build.sh OUT                      # epdbridge and epdbridge-c; needs the NDK and Rust's aarch64-linux-android target
    adb push OUT try.sh /data/local/tmp/ # then, as root: sh /data/local/tmp/try.sh /data/local/tmp/OUT   (from memory only)
    cargo test                           # the parts that only read text and bytes, on any computer

| File | |
|---|---|
| `conf` | `epd.conf`: the engine's settings |
| `feed` | the `events` file E-Ink Settings writes |
| `desk` | which app is in front, the lock screen, typing, the Quick Panel |
| `pad` | an app's writing area and brush |
| `ring` | `epd_ring` and `epd_page`: boxes an app wants shown |
| `tablet` | the engine's `Host` on the tablet; the trace |
| `display` | the loop |
| `look_after` | the two programs, and the way back to C |

`send_trace=1` in `epd.conf` writes each update to `/data/local/tmp/epd-sends.log`: time, number, reason, wave, full, box, result; and lines
`R` (a new picture), `L` (a look), `U` (an update's call), `P` (a turn over 3 ms) with their start and length in ms.

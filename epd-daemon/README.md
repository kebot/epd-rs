# epd-daemon: the display engine as a program

`epdbridge` on the Go 10.3, in Rust. Started by init with the arguments the C engine had, it looks after two programs, both itself:

| Program | What it does |
|---|---|
| `epdbridge --display` | everything that is drawn: the engine (`../epd-engine`) on the real panel (`../epd-boox`), with the pen, touch and screen from `../epd-linux` |
| `epdbridge --helper` | what E-Ink Settings asks for that needs the system's rights (the Quick Panel's switches, launches, Close all, the time zone, restart and power off), the `state` file, the status row, the touch chip after a wake, and our accessibility service turned back on. It never opens the panel |

An engine that ends is started again after a second. One that is silent for 10 s is stopped and started again. After three failures within a
minute it rests 30 s before the next try; the helper runs on meanwhile. Nothing written in C runs on the tablet.

    sh build.sh OUT                      # epdbridge; needs the NDK and Rust's aarch64-linux-android target
    adb push OUT try.sh /data/local/tmp/ # then, as root: sh /data/local/tmp/try.sh /data/local/tmp/OUT   (from memory only)
    cargo test                           # the parts that only read text and bytes, on any computer

| File | |
|---|---|
| `conf` | `epd.conf`: the engine's settings |
| `feed` | the `events` file E-Ink Settings writes |
| `desk` | which app is in front, the lock screen, typing, the Quick Panel |
| `pad` | an app's writing area and brush |
| `ring` | `epd_ring` and `epd_page`: boxes an app wants shown |
| `window` | which window is in front, and whether the screen is on: one rule for the display and the helper |
| `pace` | how soon the loop turns again, when it looks inside the picture, a tap on the keys |
| `helper` | the helper's decisions: `ask` (the event words, checked), `stock` (the refresh mode of the app in front), `android` (what Android's tools print); no file or command in them |
| `helper::shell` | the helper on the tablet: files, the screen's property, Android's tools, the commands |
| `files` | small files shared with E-Ink Settings |
| `tablet` | the engine's `Host` on the tablet; the trace |
| `display` | the loop |
| `restart` | how long before the engine is started again |
| `look_after` | the two programs, started again when they end or hang |

`send_trace=1` in `epd.conf` writes each update to `/data/local/tmp/epd-sends.log`: time, number, reason, wave, full, box, result, and a last column that is always -1; and lines
`R` (a new picture), `L` (a look), `U` (an update's call), `P` (a turn over 3 ms) with their start and length in ms.

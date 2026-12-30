# epd-linux: the standard half of the tablet

What any Linux or Android device with a pen and a DRM display has. It knows neither the E Ink driver (`../epd-boox`) nor the
engine. Needs root. On other systems only `which.rs` is built, so its tests run anywhere.

| File | Holds |
|---|---|
| `src/input.rs` | The pen and the touch screen (evdev). Nothing is grabbed: Android keeps getting every event |
| `src/screen.rs` | Which of Android's buffers is on the screen (DRM), and its pixels. The picture's size is the caller's |
| `src/which.rs` | The choices, without the kernel: which device is the pen or the touch screen, which buffer is the picture |
| `src/sys.rs` | Kernel calls, all of the `unsafe`; the clock, waiting, a file's lock, Android's properties |

Two things here were learned on the Go 10.3 and may not hold elsewhere: exported buffer handles stay open
(`screen::find`), and small boxes flush the processor's cache themselves, because the kernel's sync did nothing
(`Map::part` in `sys.rs`).

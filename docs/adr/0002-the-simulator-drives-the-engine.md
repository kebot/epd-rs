# The simulator drives the engine, not the daemon

`epd-sim` tests the engine (`epd-engine`) through its `Host`. It does not run the daemon's loop (`epd-daemon/src/display.rs::run`). It has a small loop of its own, `epd-sim/src/host.rs::run`, that turns the scene's signals into engine calls.

The daemon's loop reads Android: the `events` and `state` files, a property, the keyboard's file and the app's ring. What it decides from them is in modules that are tested on any computer: `desk`, `feed`, `pace`, `ring`, `pad`, `conf`. What is left in `display.rs` is reading those files and the order of the calls.

For the simulator to run that loop, its scenes would have to be written as Android's files instead of signals (an app in front, typing, speed, an app's ask). The tests would then be about the daemon's file formats, which are tested already, and no longer about the engine.

What the two loops do differently, so a result in the simulator is read with it in mind:

- The daemon asks for a clean pass when it starts (`ask_clean`): it does not know what the program before it left on the glass. A scene starts from a known picture.
- The daemon waits by `Pace::quiet` (quick for 6 s after anything happened). The simulator's wait counts from the last thing that happened.
- The daemon also looks inside an unchanged buffer for a changed picture (`changed_inside`). The simulator notices a new picture by its buffer only.

Revisit this if a bug turns up in the order of the daemon's calls that a test here would have caught.

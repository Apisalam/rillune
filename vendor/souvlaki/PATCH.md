# vendor/souvlaki — why this exists

souvlaki 0.9.3 (MIT) as published, with its Linux part (`src/platform/mpris/zbus.rs`) mended.
The Windows and macOS parts are byte for byte the published ones.

- It woke up a hundred times a second for as long as the program ran, also at rest. Now it
  sleeps until it is told something.
- Without a D-Bus session its thread panicked. Now there are simply no media controls.
- `Position` stood still between two reports and never said that the listener had jumped.
  Now it moves on by itself, and a jump sends `Seeked`. `PlaybackStatus` is told only when
  it changes, not with every second.
- Each track has a `mpris:trackid` of its own, so `SetPosition` for a track that has gone
  does nothing, as the specification asks.
- `DesktopEntry` (the icon on GNOME's and KDE's card), `Shuffle` and `LoopStatus` are there.
- A second window whose name is taken gets the name of an instance.

`src/lib.rs` has `LoopStatus` and the event `SetLoop` for it. Examples, tests and their
dependencies are left out of `Cargo.toml`. Wired up in the root `Cargo.toml` under
`[patch.crates-io]`.

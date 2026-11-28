# vendor/signalsmith-stretch: why this exists

Rillune's independent pitch (`rillune-core/src/dsp.rs`, `Shifter`) runs the
Signalsmith Stretch time-stretcher at a time ratio of one, transposing only.

The crates.io wrapper `signalsmith-stretch 0.1.3` (MIT, © Colin Marc) generates its
FFI bindings with `bindgen` in `build.rs`, which needs libclang on every machine
that builds. Windows developer machines with only MSVC don't have it, and neither
does the Android NDK set up by `cargo-ndk`, unless LLVM is installed separately.

## The patch

- `build.rs`: only the `cc` step is kept (C++14, `src/wrapper.cpp`); the `bindgen`
  step is removed.
- `src/lib.rs`: `mod sys` declares the C API of `src/wrapper.h` by hand instead of
  `include!`-ing the generated bindings. The functions and their signatures match
  the header exactly; nothing else in the file is changed.
- `Cargo.toml`: rewritten without `bindgen` and without the unused `dasp`
  dependency or the examples' dev-dependencies.
- Removed to keep the tree small: `signalsmith-stretch/web`, `signalsmith-stretch/cmd`,
  `signalsmith-linear/tests`, `src/bindgen.h`, `examples/`.

The C++ headers in `signalsmith-stretch/` and `signalsmith-linear/` are the
crates.io sources byte for byte (MIT, © Signalsmith Audio; see their LICENSE.txt
files). Rillune depends on this folder by path from `crates/rillune-core`.

#!/usr/bin/env bash
# Everything Rillune can prove without a network: the lints, the unit tests, playback of a
# generated recording, the design numbers a release has to hold, the decoders,
# the word stamps a karaoke line is coloured by, and the radio that turns one song into a
# queue of songs like it. Each check writes its
# evidence next to itself, so running it twice measures the same thing twice.
set -uo pipefail
cd "$(dirname "$0")/.."
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$HOME/.cache/rillune-target}"
export PATH="$HOME/.cargo/bin:$PATH"
fixtures="${TMPDIR:-/tmp}/rillune-fixtures"
fail=0
report() {
  name="$1"
  shift
  cargo run --quiet -- "$@" >/dev/null 2>&1
  code=$?
  printf '%-10s exit=%s\n' "$name" "$code"
  [ "$code" -eq 0 ] || fail=1
}
# A shipped app carries no unfinished business in its own source, so the lints are
# part of the gate rather than an errand for later.
lints=$(cargo clippy --quiet 2>&1 | grep -cE '^warning')
printf '%-10s warnings=%s\n' lints "$lints"
[ "$lints" -eq 0 ] || fail=1
cargo test >/dev/null 2>&1
code=$?
printf '%-10s exit=%s\n' tests "$code"
[ "$code" -eq 0 ] || fail=1
report theme --verify-theme evidence/audit-theme.json
# The settings page is audited against the app's own sources: a control that changes
# nothing, or a setting nothing can reach, fails the build.
report settings --verify-settings evidence/settings-audit.json
report audio --verify-audio evidence/audio-smoke.json
report decoders --verify-files "$fixtures" evidence/decode-files.json
report lyrics --verify-lyrics evidence/lyrics-words.json
report spectrum --verify-spectrum evidence/spectrum-check.json
report sort --verify-sort evidence/sort-order.json
report package --verify-package evidence/package.json
# A proof drives the real window the way a listener would, rather than asking the binary
# to examine itself.
proof() {
  name="$1"
  shift
  bash "$@" >/dev/null 2>&1
  code=$?
  printf '%-10s exit=%s\n' "$name" "$code"
  [ "$code" -eq 0 ] || fail=1
}
proof radio tools/verify-radio.sh
proof toggles tools/verify-toggles.sh
proof settings tools/verify-settings.sh
proof frame tools/verify-frame.sh
proof sound tools/verify-sound.sh
proof frames tools/measure-frames.sh
exit "$fail"

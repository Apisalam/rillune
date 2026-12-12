#!/usr/bin/env bash
# Rillune on your own Mac: builds it for this processor, runs every test, measures what the three
# designs take (memory and processor, starting, playing, at rest) and puts it all in one zip on the
# Desktop. Nothing is sent anywhere, and your own library is not opened: the measured windows play
# three made-up tones from a folder of their own, without sound.
#
#   tools/mac-check.sh            everything (about 25 minutes on an M1)
#   tools/mac-check.sh quick      the tests are left out (about 12 minutes)
set -uo pipefail
cd "$(dirname "$0")/.."
say() { printf '\n\033[1m%s\033[0m\n' "$*"; }
xcode-select -p >/dev/null 2>&1 || { echo "First: xcode-select --install (Apple's command line tools), then run this again."; exit 1; }
command -v cargo >/dev/null || { echo "First: Rust, from https://rustup.rs (one command), then open a new Terminal and run this again."; exit 1; }
command -v sqlite3 >/dev/null || { echo "sqlite3 is missing; it comes with macOS. Is PATH changed?"; exit 1; }
# The window's shaders are compiled by Apple's Metal compiler, which comes with Xcode and not
# with the command line tools alone; without it the build stops minutes in.
xcrun --find metal >/dev/null 2>&1 || {
  echo "First: Xcode, from the App Store, opened once; then in Terminal:"
  echo "  sudo xcode-select -s /Applications/Xcode.app && xcodebuild -downloadComponent MetalToolchain"
  echo "and run this again."
  exit 1
}

out="$HOME/Desktop/rillune-mac-check"
rm -rf "$out" && mkdir -p "$out"
{
  sw_vers; uname -m; sysctl -n machdep.cpu.brand_string; echo "memory: $(( $(sysctl -n hw.memsize) / 1073741824 )) GB"
  rustc --version; git log -1 --format='%h %s' 2>/dev/null
} > "$out/machine.txt"

say "1 of 3: building (the first time takes a while)"
start=$(date +%s)
cargo build --profile dist --locked > "$out/build-log.txt" 2>&1
built=$?
tail -3 "$out/build-log.txt" | tee "$out/build.txt"
if [ "$built" != 0 ]; then
  echo "The build failed; all of it is in $out/build-log.txt. The errors:"
  grep -E -A12 "^error" "$out/build-log.txt" | head -60
  exit 1
fi
echo "seconds: $(( $(date +%s) - start ))" >> "$out/build.txt"
ls -l target/dist/rillune >> "$out/build.txt"
# Without it macOS lets nobody look at the program's memory, not even its own user.
codesign --force --sign - --entitlements .github/look/debug.plist target/dist/rillune

if [ "${1:-}" != quick ]; then
  say "2 of 3: every test"
  cargo test --workspace --release --locked > "$out/tests.txt" 2>&1
  grep -E "^test result" "$out/tests.txt" | awk '{p+=$4;f+=$6} END{print p" passed, "f" failed"}' | tee "$out/tests-summary.txt"
  grep -E "FAILED|panicked" "$out/tests.txt" >> "$out/tests-summary.txt"
fi

say "3 of 3: memory and processor of the main window, Columns and Classic (do not use the Mac meanwhile)"
bash .github/look/memory.sh "$out/memory" "$PWD/target/dist/rillune" > "$out/memory-run.txt" 2>&1
grep -E "^== |phys_footprint:|phys_footprint_peak|cpu" "$out/memory/said.txt" > "$out/memory-summary.txt"
cat "$out/memory-summary.txt"

(cd "$HOME/Desktop" && rm -f rillune-mac-check.zip && zip -qr rillune-mac-check.zip rillune-mac-check)
say "Done. Send me $HOME/Desktop/rillune-mac-check.zip"
cat <<'E'

Then, by hand, in the window this opens (your own library, as you use it):
  1. The three lights at the top left: close, minimise, full screen; their marks show when the pointer is over them.
  2. Cmd+Q quits, Cmd+W closes the window, Cmd+M minimises, Ctrl+Cmd+F goes full screen and back.
  3. Drag the top bar's empty part: the window moves. Drag the search field or a button: it does not.
  4. Settings, Look, the design Columns: drag the song's place and the volume in its toolbar. The window stays.
E
open target/dist/rillune 2>/dev/null || true

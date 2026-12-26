#!/usr/bin/env bash
# Rillune on your own Mac: builds it for this processor, runs every test, measures what the three
# designs take (memory and processor, starting, playing, at rest) and puts it all in one zip on the
# Desktop. Nothing is sent anywhere, and your own library is not opened: the measured windows play
# three made-up tones from a folder of their own, without sound.
#
#   tools/mac-check.sh            everything (about 25 minutes on an M1)
#   tools/mac-check.sh quick      the tests are left out (about 12 minutes)
#   tools/mac-check.sh iphone     the iPhone app instead: built, shown in a simulator, photographed
#                                 (needs Xcode with an iOS simulator, and Flutter)
set -uo pipefail
cd "$(dirname "$0")/.."
say() { printf '\n\033[1m%s\033[0m\n' "$*"; }
xcode-select -p >/dev/null 2>&1 || { echo "First: xcode-select --install (Apple's command line tools), then run this again."; exit 1; }
command -v cargo >/dev/null || { echo "First: Rust, from https://rustup.rs (one command), then open a new Terminal and run this again."; exit 1; }
command -v sqlite3 >/dev/null || { echo "sqlite3 is missing; it comes with macOS. Is PATH changed?"; exit 1; }
if [ "${1:-}" = iphone ]; then
  command -v flutter >/dev/null || { echo "First: Flutter 3.50.1, from https://docs.flutter.dev/install, then run this again."; exit 1; }
  command -v cliclick >/dev/null || echo "Without cliclick (brew install cliclick) the car's screen is not walked through."
  out="$HOME/Desktop/rillune-iphone-check"
  rm -rf "$out" && mkdir -p "$out"
  say "1 of 2: building the iPhone app (the first time takes a while)"
  CARGO_PROFILE_DIST_LTO=thin bash tools/build-ios.sh simulator tool/look.dart > "$out/build-log.txt" 2>&1 || { tail -40 "$out/build-log.txt"; exit 1; }
  say "2 of 2: showing it in the simulator (do not use the Mac meanwhile)"
  bash .github/look/look-ios.sh mobile/build/ios/iphonesimulator/Runner.app "$out" > "$out/look-log.txt" 2>&1
  grep -a LOOK "$out/app.log" | tail -30
  say "The pictures are in $out"
  exit 0
fi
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

say "1 of 4: building (the first time takes a while)"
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
  say "2 of 4: every test"
  cargo test --workspace --release --locked > "$out/tests.txt" 2>&1
  grep -E "^test result" "$out/tests.txt" | awk '{p+=$4;f+=$6} END{print p" passed, "f" failed"}' | tee "$out/tests-summary.txt"
  grep -E "FAILED|panicked" "$out/tests.txt" >> "$out/tests-summary.txt"
fi

say "3 of 4: the three designs at rest and playing, and the app's pictures of itself (do not use the Mac meanwhile)"
rm -f dist/*.dmg
if bash tools/package-macos.sh > "$out/package.txt" 2>&1; then
  place=$(mktemp -d)
  hdiutil attach dist/*.dmg -mountpoint "$place/dmg" -nobrowse >> "$out/package.txt" 2>&1
  ditto "$place/dmg/Rillune.app" "$place/Rillune.app"; hdiutil detach "$place/dmg" >> "$out/package.txt" 2>&1
  codesign --force --sign - --entitlements .github/look/debug.plist "$place/Rillune.app" 2>> "$out/package.txt"
  bash .github/look/mac.sh "$place/Rillune.app" "$out/designs"
  rm -rf "$place"
else
  echo "Rillune.app could not be packed; see $out/package.txt"
fi

say "4 of 4: memory and processor of the main window, Columns and Classic (do not use the Mac meanwhile)"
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

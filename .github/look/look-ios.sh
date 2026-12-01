#!/usr/bin/env bash
# Shows the iPhone app in a simulator: mobile/tool/look.dart walks through it, this makes the
# songs, takes the pictures and measures.  look-ios.sh <Runner.app> <folder for what it finds>
set -x
app=$1; out=$2; mkdir -p "$out"
device=$(xcrun simctl list devices available | grep -E "^ +iPhone [0-9]+( Pro)? \(" | tail -1 | sed -E 's/.*\(([0-9A-F-]{36})\).*/\1/')
xcrun simctl list devices available | grep "$device" | tee "$out/device.txt"
xcrun simctl boot "$device"; xcrun simctl bootstatus "$device" -b
xcrun simctl status_bar "$device" override --time 9:41 --batteryState charged --batteryLevel 100
xcrun simctl install "$device" "$app"
data=$(xcrun simctl get_app_container "$device" app.rillune.player data)
mkdir -p "$data/Documents" songs
python3 - <<'PY'
import math, struct, wave
for name, f in (('Lantern Hill', 262), ('Paper Boats', 330), ('Night Ferry', 392)):
    w = wave.open(f'songs/{name}.wav', 'wb'); w.setparams((2, 2, 44100, 0, 'NONE', '')); n = 44100 * 30
    w.writeframes(b''.join(struct.pack('<hh', *(int(9000 * math.sin(2 * math.pi * f * k * i / 44100) * (.6 + .4 * math.sin(i / 9000))) for k in (1, 1.5))) for i in range(n))); w.close()
PY
cp "songs/Lantern Hill.wav" "$data/Documents/"
afconvert -f flac -d flac "songs/Paper Boats.wav" "$data/Documents/Paper Boats.flac"
afconvert -f m4af -d aac -b 192000 "songs/Night Ferry.wav" "$data/Documents/Night Ferry.m4a"
ls -l "$data/Documents"
xcrun simctl launch --console-pty "$device" app.rillune.player > "$out/app.log" 2>&1 &
seen=0
# The car's screen, in a window of the Simulator of its own.
drive() {
  open -a Simulator --args -CurrentDeviceUDID "$device"; sleep 12
  osascript -e 'tell application "System Events" to tell process "Simulator"
    set frontmost to true
    click menu item "CarPlay" of menu 1 of menu item "External Displays" of menu 1 of menu bar item "I/O" of menu bar 1
  end tell'
  sleep 10
  xcrun simctl io "$device" screenshot --display=external "$out/car-home.png"; screencapture -x "$out/car-mac.png"
  osascript -e 'tell application "System Events" to get {name, position, size} of every window of process "Simulator"' | tee "$out/car-windows.txt"
  # The car's screen is 800 by 480, a little smaller in its window.
  read -r x y < <(osascript -e 'tell application "System Events" to get position of (first window of process "Simulator" whose name contains "CarPlay")' | tr -d ,)
  # A click that is too short is none.
  tap() { local at="$((x + 24 + $1 * 409 / 800)),$((y + 62 + $2 * 245 / 480))"; cliclick "m:$at" w:200 "dd:$at" w:180 "du:$at"; sleep "$3"; xcrun simctl io "$device" screenshot --display=external "$out/car-$4.png"; }
  # The first click only brings the window to the front.
  tap 600 420 2 0
  tap 202 283 10 1-home
  xcrun simctl spawn "$device" log show --last 1m --style compact 2>/dev/null | grep -aiE 'rillune' | grep -aiE 'carplay|scene|launch|entitle|deny|denied|fail|error' | tail -60 > "$out/car-log.txt"
  tap 365 60 4 2-mixes
  tap 540 60 4 3-library
  tap 715 60 4 4-songs
  tap 400 200 7 5-playing
  tap 160 45 4 6-back
  xcrun simctl io "$device" screenshot "$out/car-phone.png"
}
for _ in $(seq 1 420); do
  sleep 1
  while read -r name; do
    seen=$((seen + 1)); sleep 1; xcrun simctl io "$device" screenshot "$out/$name.png"
    pid=$(pgrep -f "Runner.app/Runner" | head -1); [ -n "$pid" ] && vmmap --summary "$pid" 2>/dev/null | grep -E "Physical footprint" > "$out/memory-$name.txt"
  done < <(grep -oE "LOOK shot [0-9a-z-]+" "$out/app.log" | awk '{print $3}' | tail -n +$((seen + 1)) | tr -d '\r')
  grep -q "LOOK car now" "$out/app.log" && [ -z "${drove:-}" ] && { drove=1; drive; }
  grep -qE "LOOK (done|broken)" "$out/app.log" && break
done
grep -a LOOK "$out/app.log"
tail -30 "$out/app.log"; cat "$out"/memory-*.txt
find "$data" -maxdepth 4 | head -40 > "$out/container.txt"
xcrun simctl spawn "$device" log show --last 6m --style compact --predicate 'process == "Runner" AND (messageType == error OR messageType == fault)' 2>/dev/null | tail -60 > "$out/system.log"
ls ~/Library/Logs/DiagnosticReports 2>/dev/null | grep -i runner && cp ~/Library/Logs/DiagnosticReports/Runner* "$out/" 2>/dev/null
grep -q "LOOK done" "$out/app.log"

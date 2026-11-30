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
for _ in $(seq 1 240); do
  sleep 1
  while read -r name; do
    seen=$((seen + 1)); sleep 1; xcrun simctl io "$device" screenshot "$out/$name.png"
    pid=$(pgrep -f "Runner.app/Runner" | head -1); [ -n "$pid" ] && vmmap --summary "$pid" 2>/dev/null | grep -E "Physical footprint" > "$out/memory-$name.txt"
  done < <(grep -oE "LOOK shot [0-9a-z-]+" "$out/app.log" | awk '{print $3}' | tail -n +$((seen + 1)) | tr -d '\r')
  grep -qE "LOOK (done|broken)" "$out/app.log" && break
done
grep -a LOOK "$out/app.log"
tail -30 "$out/app.log"; cat "$out"/memory-*.txt
find "$data" -maxdepth 4 | head -40 > "$out/container.txt"
xcrun simctl spawn "$device" log show --last 6m --style compact --predicate 'process == "Runner" AND (messageType == error OR messageType == fault)' 2>/dev/null | tail -60 > "$out/system.log"
ls ~/Library/Logs/DiagnosticReports 2>/dev/null | grep -i runner && cp ~/Library/Logs/DiagnosticReports/Runner* "$out/" 2>/dev/null
grep -q "LOOK done" "$out/app.log"

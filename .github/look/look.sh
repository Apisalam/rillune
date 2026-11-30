#!/usr/bin/env bash
# Shows the window on a machine nobody sits at: pictures of it, what it needs of memory, and
# whether its buttons do what they say.  look.sh <program> <folder for what it finds>
set -x
app=$1; out=$2; mkdir -p "$out"; data=$(mktemp -d)
sqlite3 "$data/library.sqlite" "CREATE TABLE state(key TEXT PRIMARY KEY,data TEXT);INSERT INTO state VALUES('settings','{\"first_run\":false,\"auto_update\":false,\"offline\":false}');INSERT INTO state VALUES('slim','{\"seen\":\"0.3.1\"}');"
export RILLUNE_DATA_DIR="$data" RILLUNE_MUTE=1 RILLUNE_NO_SYSTEM=1 RILLUNE_MEMORY=1
cp "$app" "$out/rillune"; app=$out/rillune; sync
mac() { [ "$(uname)" = Darwin ]; }
shot() { if mac; then screencapture -x "$out/$1.png"; else import -window root "$out/$1.png"; fi; }
click() { if mac; then cliclick "c:$1,$2"; else xdotool mousemove "$1" "$2" click 1; fi; sleep 2; }
mem() {
  if mac; then footprint -p "$pid" > "$out/memory-$1.txt" 2>&1; vmmap --summary "$pid" > "$out/vmmap-$1.txt" 2>&1; grep -E "Physical footprint|phys_footprint" "$out/vmmap-$1.txt" "$out/memory-$1.txt"
  else awk '/^(Pss|Private_Dirty|Private_Clean|Rss):/{s[$1]+=$2} END{for(k in s) print k, s[k]/1024, "MB"}' "/proc/$pid/smaps" > "$out/memory-$1.txt"; cat "$out/memory-$1.txt"; fi
}
if [ -n "${BUNDLE:-}" ]; then
  open -n --env RILLUNE_DATA_DIR="$data" --env RILLUNE_MUTE=1 --env RILLUNE_NO_SYSTEM=1 --stderr "$out/app.log" "$BUNDLE"; sleep 4
  pid=$(pgrep -nx rillune); ps eww "$pid" | tr ' ' '
' | grep -E "^Malloc" | tee "$out/env.txt"
else
  "$app" > "$out/app.log" 2>&1 & pid=$!
fi
sleep 14; shot 1-start; mem 1-start
if mac; then system_profiler SPDisplaysDataType | grep -iE "resolution|retina" > "$out/display.txt"; osascript -e 'tell application "System Events" to get {position, size} of window 1 of (first process whose unix id is '"$pid"')' > "$out/window.txt" 2>&1; else xdotool search --pid "$pid" getwindowgeometry > "$out/window.txt" 2>&1; fi
cat "$out/window.txt"
read -r X Y W H < <(tr -c '0-9\n-' ' ' < "$out/window.txt" | tr -s ' \n' ' ' | awk '{print $1,$2,$3,$4}')
if ! mac; then for w in $(xdotool search --name "^Rillune$"); do eval "$(xdotool getwindowgeometry --shell "$w")"; [ "$WIDTH" -gt 300 ] && break; done; W=$WIDTH; H=$HEIGHT; fi
echo "window at $X,$Y size $W,$H" | tee "$out/place.txt"
# The side panel's button: second of the group at the right of the bar, at the foot.
PANEL_X=346; [ "$W" -lt 1200 ] && PANEL_X=311
if true; then click $((X + W - PANEL_X)) $((Y + H - 44)); shot 2-panel; click $((X + W - PANEL_X)) $((Y + H - 44)); shot 3-panel-again; fi
# A search, and one click on the first song found.
click $((X + W / 2 + 150)) $((Y + 32)); if mac; then cliclick t:"kevin macleod"; else xdotool type "kevin macleod"; fi; sleep 14; shot 4-search
click $((X + W / 2)) $((Y + 270)); sleep 12; shot 5-one-click
sleep 30; mem 2-later; shot 6-playing
# Scrolled a lot, then left alone.
for i in 1 2 3 4 5 6; do if mac; then osascript -e 'tell application "System Events" to key code 121' 2>/dev/null; else xdotool key Next; fi; sleep 1; done
mem 3-scrolled; shot 7-scrolled; sleep 60; mem 4-rest; shot 8-rest
if mac; then heap -s "$pid" 2>/dev/null | head -60 > "$out/heap.txt"; top -l 2 -s 10 -pid "$pid" -stats pid,cpu,mem | tail -1 > "$out/cpu.txt"; else top -b -n 2 -d 10 -p "$pid" | tail -1 > "$out/cpu.txt"; fi
if ! mac; then awk '/^[0-9a-f]+-[0-9a-f]+ /{n=$6==""?"[anon]":$6} /^Pss:/{p[n]+=$2} END{for(k in p) print p[k]/1024, k}' "/proc/$pid/smaps" | sort -rn | head -25 > "$out/what.txt"; fi
rm -f "$out/rillune"; kill "$pid"; sleep 2; kill -9 "$pid" 2>/dev/null; true

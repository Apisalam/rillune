#!/usr/bin/env bash
# Shows every theme on a machine nobody sits at, in dark and light, presses the window's own
# buttons, and says whether the programs Rillune needs are there.  themes.sh <folder>
# The installed Rillune is meant: /Applications/Rillune.app, or the package's.
set -x
out=$1; mkdir -p "$out"; out=$(cd "$out" && pwd)
mac() { [ "$(uname)" = Darwin ]; }
if mac; then exe=/Applications/Rillune.app/Contents/MacOS/rillune; ffmpeg=/Applications/Rillune.app/Contents/Helpers/ffmpeg
else exe=/usr/bin/rillune; ffmpeg=/usr/lib/rillune/ffmpeg; fi
"$ffmpeg" -hide_banner -version | head -1 | tee "$out/said.txt"
shot() { sleep 1; if mac; then screencapture -x "$out/$1.png"; else import -window root "$out/$1.png"; fi; }
click() { if mac; then cliclick "c:$1,$2"; else xdotool mousemove "$1" "$2" click 1; fi; sleep 2; }
songs=$(mktemp -d)
VERSION=$(grep -m1 ^version Cargo.toml | cut -d "\"" -f 2)
python3 - "$songs" <<'PY'
import math, struct, sys, wave
for name, f in (('Lantern Hill', 262), ('Paper Boats', 330), ('Night Ferry', 392)):
    w = wave.open(f'{sys.argv[1]}/{name}.wav', 'wb'); w.setparams((2, 2, 44100, 0, 'NONE', '')); n = 44100 * 60
    w.writeframes(b''.join(struct.pack('<hh', *(int(9000 * math.sin(2 * math.pi * f * k * i / 44100)) for k in (1, 1.5))) for i in range(n))); w.close()
PY
for s in "Lantern Hill:flac:flac" "Paper Boats:libopus:opus" "Night Ferry:aac:m4a"; do IFS=: read -r n c e <<< "$s"; "$ffmpeg" -v error -y -i "$songs/$n.wav" -c:a "$c" "$songs/$n.$e" && echo "made $n.$e" | tee -a "$out/said.txt"; rm -f "$songs/$n.wav"; done
run() { # name edition settings
  data=$(mktemp -d); [ -n "${KEEP:-}" ] && data=$KEEP
  [ -f "$data/library.sqlite" ] || sqlite3 "$data/library.sqlite" "CREATE TABLE state(key TEXT PRIMARY KEY,data TEXT);"
  sqlite3 "$data/library.sqlite" "INSERT OR REPLACE INTO state VALUES('settings','{\"first_run\":false,\"auto_update\":false,\"offline\":false,$3}');INSERT OR REPLACE INTO state VALUES('slim','{\"seen\":\"$VERSION\"$4}');"
  export RILLUNE_DATA_DIR="$data" RILLUNE_MUTE=1 RILLUNE_NO_SYSTEM=1
  "$exe" $2 > "$out/$1.log" 2>&1 & pid=$!
  sleep 15; shot "$1"
  if mac; then osascript -e 'tell application "System Events" to get {position, size} of window 1 of (first process whose unix id is '"$pid"')' | tr -c '0-9\n-' ' ' | tr -s ' ' > "$out/w.txt"; read -r X Y W H < "$out/w.txt"
  else for w in $(xdotool search --name "Rillune"); do eval "$(xdotool getwindowgeometry --shell "$w")"; [ "$WIDTH" -gt 250 ] && break; done; W=$WIDTH; H=$HEIGHT; fi
  echo "$1: window at $X,$Y size $W,$H" | tee -a "$out/said.txt"
}
over() { kill "$pid" 2>/dev/null; sleep 2; kill -9 "$pid" 2>/dev/null; true; }
run window-dark --slim '"color_mode":"Dark"'
# Its own three buttons, at the right of the top bar: 10 from the edge, 40 wide, 2 between.
place() { if mac; then osascript -e 'tell application "System Events" to get {position, size} of window 1 of (first process whose unix id is '"$pid"')' | tr -c '0-9
-' ' ' | tr -s ' ' > "$out/w.txt"; read -r X Y W H < "$out/w.txt"; else for w in $(xdotool search --name "Rillune"); do eval "$(xdotool getwindowgeometry --shell "$w")"; [ "$WIDTH" -gt 250 ] && break; done; W=$WIDTH; H=$HEIGHT; fi; }
click $((X + W - 72)) $((Y + 32)); shot window-maximized; place; echo "maximized: $X,$Y $W,$H" | tee -a "$out/said.txt"
click $((X + W - 72)) $((Y + 32)); sleep 1; shot window-back; place; echo "back: $X,$Y $W,$H" | tee -a "$out/said.txt"
click $((X + W - 114)) $((Y + 32)); shot window-minimized; over
run window-light --slim '"color_mode":"Light"'
click $((X + W - 10 - 20)) $((Y + 32)); sleep 3; if kill -0 "$pid" 2>/dev/null; then echo "close did not close" | tee -a "$out/said.txt"; else echo "close closes" | tee -a "$out/said.txt"; fi; over
run window-plain --slim '"color_mode":"Dark"' ',"plain":true'; over
run window-settings --slim '"color_mode":"Dark"'; if mac; then cliclick kd:cmd t:, ku:cmd; else xdotool key ctrl+comma; fi; sleep 2; shot window-settings; over
key() { if mac; then case $1 in Escape) cliclick kp:esc;; *) cliclick "t:$1";; esac; else xdotool key "$1"; fi; sleep 3; }
run window-mini --slim '"color_mode":"Dark"'; click $((X + W / 2)) $((Y + H - 120)); key p; shot window-mini; place; echo "mini: $X,$Y $W,$H" | tee -a "$out/said.txt"; click $((X + W - 72)) $((Y + 20)); shot window-from-mini; place; echo "from mini: $X,$Y $W,$H" | tee -a "$out/said.txt"; key f; sleep 3; shot window-full; key Escape; over
run welcome --slim '"first_run":true'; over
run classic --lite '"theme":"Classic"'; click $((X + 100)) $((Y + 100)); shot classic-touched; over
run columns --full '"theme":"Columns","edition":"full"'; sleep 12; shot columns-later; click $((X + W / 2)) $((Y + H / 2)); shot columns-touched; click $((X + W - 60)) $((Y + 20)); shot columns-max; over
run columns-memory --full '"theme":"Columns","edition":"full"'; sleep 20
if mac; then footprint -p "$pid" | sed -n 1,18p | tee -a "$out/said.txt"; else grep -E "^(Rss|Pss|Private_Dirty)" "/proc/$pid/smaps_rollup" | tee -a "$out/said.txt"; fi; over
run columns-mini --full '"theme":"Columns","edition":"full"'; click $((X + W / 2)) $((Y + H / 2)); key p; shot columns-mini; key p; click $((X + W / 2)) $((Y + H / 2)); key f; sleep 2; shot columns-full; key Escape; over
run columns-edit --full '"theme":"Columns","edition":"full"'; click $((X + W / 2)) $((Y + H / 2)); click $((X + W - 230)) $((Y + 20)); shot columns-edit
a=$((X + 60)); b=$((Y + 260)); c=$((X + W / 2)); d=$((Y + 200))
if mac; then cliclick "m:$a,$b" w:200 "dd:$a,$b" w:200 "dm:$((a + 20)),$b" w:80 "dm:$((a + 80)),$((b - 20))" w:80 "dm:$((c - 40)),$d" w:80 "dm:$c,$d" w:200; shot columns-dragging; cliclick "du:$c,$d"; else xdotool mousemove $a $b mousedown 1 sleep 0.2 mousemove $((a + 20)) $b sleep 0.1 mousemove $((a + 80)) $((b - 20)) sleep 0.1 mousemove $c $d sleep 0.3; shot columns-dragging; xdotool mouseup 1; fi
shot columns-dragged
# A card of the box into a panel, and the box by its title.
pull() { if mac; then cliclick "m:$1,$2" w:200 "dd:$1,$2" w:200 "dm:$(($1 - 20)),$2" w:80 "dm:$((($1 + $3) / 2)),$((($2 + $4) / 2))" w:80 "dm:$3,$4" w:200 "du:$3,$4"; else xdotool mousemove $1 $2 mousedown 1 sleep 0.2 mousemove $(($1 - 20)) $2 sleep 0.1 mousemove $((($1 + $3) / 2)) $((($2 + $4) / 2)) sleep 0.1 mousemove $3 $4 sleep 0.3 mouseup 1; fi; sleep 2; }
pull $((X + W - 100)) $((Y + H - 318)) $((X + 60)) $((Y + 260)); shot columns-card
pull $((X + W - 330)) $((Y + H - 400)) $((X + W / 2)) $((Y + 150)); shot columns-box; over
if mac; then run columns-light --full '"theme":"Columns","edition":"full"'; over; fi
cat "$out/said.txt"

#!/usr/bin/env bash
# How much memory the window takes, with a picture as large as a dense screen's, and what it
# is made of.  memory.sh <folder> <program>
set -x
out=$1; mkdir -p "$out"; out=$(cd "$out" && pwd); exe=$2
VERSION=$(grep -m1 ^version Cargo.toml | cut -d "\"" -f 2)
songs=$(mktemp -d)
python3 - "$songs" <<'PY'
import math, struct, sys, wave
for name, f in (('Lantern Hill', 262), ('Paper Boats', 330), ('Night Ferry', 392)):
    w = wave.open(f'{sys.argv[1]}/{name}.wav', 'wb'); w.setparams((2, 2, 44100, 0, 'NONE', '')); n = 44100 * 60
    w.writeframes(b''.join(struct.pack('<hh', *(int(9000 * math.sin(2 * math.pi * f * k * i / 44100)) for k in (1, 1.5))) for i in range(n))); w.close()
PY
look() { # name
  echo "== $1" >> "$out/said.txt"
  if [ "$(uname)" = Darwin ]; then
    echo "cpu and resident KB: $(ps -o %cpu=,rss= -p "$pid")" >> "$out/said.txt"
    footprint -p "$pid" > "$out/$1-footprint.txt" 2>&1; vmmap -summary "$pid" > "$out/$1-vmmap.txt" 2>&1; heap -s "$pid" > "$out/$1-heap.txt" 2>&1
    # The totals stand after the categories, further down than the first 40 lines.
    sed -n '1,40p' "$out/$1-footprint.txt" >> "$out/said.txt"; grep -E "phys_footprint" "$out/$1-footprint.txt" >> "$out/said.txt"; screencapture -x "$out/$1.png"
  else
    cat "/proc/$pid/smaps_rollup" > "$out/$1-rollup.txt"; cat "/proc/$pid/smaps" > "$out/$1-smaps.txt"; grep -E "Rss|Pss:|Anonymous|Private_D" "$out/$1-rollup.txt" >> "$out/said.txt"; import -window root "$out/$1.png"
  fi
}
run() { # name scale settings
  data=$(mktemp -d); sqlite3 "$data/library.sqlite" "CREATE TABLE state(key TEXT PRIMARY KEY,data TEXT);"
  sqlite3 "$data/library.sqlite" "INSERT OR REPLACE INTO state VALUES('settings','{\"first_run\":false,\"auto_update\":false,\"color_mode\":\"Dark\"}');INSERT OR REPLACE INTO state VALUES('slim','{\"seen\":\"$VERSION\"$3}');"
  env RILLUNE_DATA_DIR="$data" RILLUNE_MUTE=1 RILLUNE_NO_SYSTEM=1 RILLUNE_PLAY=1 RILLUNE_SLIM_SIZE=1440x900 SLINT_SCALE_FACTOR=$2 RILLUNE_SLIM_SOAK=0.03 RILLUNE_SLIM_SONGS=60 ${WITH:-A=1} "$exe" ${HOW:---slim} "$songs" > "$out/$1.log" 2>&1 & pid=$!
  sleep 4; look "$1-start"; sleep 60; look "$1-used"; sleep 110; look "$1-rest"; kill $pid; sleep 2; kill -9 $pid 2>/dev/null
}
run dense 2 ''
if [ "$(uname)" = Darwin ]; then WITH=MallocSpaceEfficient=0 run before 2 ''; HOW=--lite run classic 2 ''; HOW=--full run columns 2 ''; fi
[ -z "${ALL:-}" ] || run plain 2 ',"plain":true'
run small 1 ''
cat "$out/said.txt"

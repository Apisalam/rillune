#!/usr/bin/env bash
# Rillune.app on a Mac nobody sits at, in its three designs: a picture of each, what each takes of
# memory and of the processor at rest and playing, the app's own pictures of its pages, and
# whether Quit keeps the queue.  mac.sh <Rillune.app> <folder for what it finds>
#
# The songs are three made-up tones in a folder of their own, without sound. Nothing here is a
# test that can fail but the last line: it says how many of the things asked for were there.
set -u
app=$(cd "$1" && pwd); exe=$app/Contents/MacOS/rillune
mkdir -p "$2"; out=$(cd "$2" && pwd); said=$out/said.txt; : > "$said"
version=$(/usr/libexec/PlistBuddy -c "Print :CFBundleShortVersionString" "$app/Contents/Info.plist")
wrong=0
say() { echo "$*" | tee -a "$said"; }
bad() { wrong=$((wrong + 1)); say "NOT RIGHT: $*"; }

work=$(mktemp -d); songs=$work/songs; mkdir -p "$songs"
trap 'rm -rf "$work"' EXIT
python3 - "$songs" <<'PY'
import math, struct, sys, wave
for name, f in (('Lantern Hill', 262), ('Paper Boats', 330), ('Night Ferry', 392)):
    w = wave.open(f'{sys.argv[1]}/{name}.wav', 'wb'); w.setparams((2, 2, 44100, 0, 'NONE', '')); n = 44100 * 180
    w.writeframes(b''.join(struct.pack('<hh', *(int(9000 * math.sin(2 * math.pi * f * k * i / 44100)) for k in (1, 1.5))) for i in range(n))); w.close()
PY

# What is in the queue: a folder named on the command line is only read into the library.
queue=$(python3 - "$songs" <<'PY'
import json, sys
songs = [f'{sys.argv[1]}/{n}.wav' for n in ('Lantern Hill', 'Paper Boats', 'Night Ferry')]
print(json.dumps({'current': 0, 'tracks': [{'id': s, 'title': s.split('/')[-1][:-4], 'artist': 'Nobody', 'source': 'Local', 'location': s, 'duration': 180.0} for s in songs]}))
PY
)

# A library of its own for every start.
library() { # settings
  data=$(mktemp -d "$work/data.XXXXXX")
  sqlite3 "$data/library.sqlite" "CREATE TABLE state(key TEXT PRIMARY KEY,data TEXT);
    INSERT INTO state VALUES('settings','{\"first_run\":false,\"auto_update\":false,\"autoplay\":false,$1}');
    INSERT INTO state VALUES('slim','{\"seen\":\"$version\"}');
    INSERT INTO state VALUES('queue','$queue');"
}
alone=(RILLUNE_MUTE=1 RILLUNE_NO_SYSTEM=1 MallocSpaceEfficient=1 RILLUNE_SLIM_SIZE=1440x900)
# Processor time of a process so far, in hundredths of a second ("0:01.23", "1:02:03.45").
spent() { ps -o time= -p "$1" | tr -d ' ' | awk -F: '{s=0; for(i=1;i<=NF;i++) s=s*60+$i; printf "%d", s*100}'; }
over() { kill "$1" 2>/dev/null; sleep 2; kill -9 "$1" 2>/dev/null; wait "$1" 2>/dev/null; }
# A person's own screen is not photographed, only a machine's.
photo() { [ -n "${CI:-}" ] && screencapture -x "$out/$1.png"; }

measure() { # name edition settings [VARIABLE=value]
  library "$3"
  env "${alone[@]}" RILLUNE_DATA_DIR="$data" ${4:-A=1} "$exe" "$2" "$songs" > "$out/$1.log" 2>&1 & pid=$!
  sleep 25
  if ! kill -0 "$pid" 2>/dev/null; then bad "$1 did not stay open"; tail -5 "$out/$1.log" | tee -a "$said"; return; fi
  photo "$1"
  a=$(spent "$pid"); sleep 30; b=$(spent "$pid")
  footprint -p "$pid" > "$out/$1-footprint.txt" 2>&1
  memory=$(grep -m1 -E "phys_footprint:" "$out/$1-footprint.txt" | sed -E 's/.*phys_footprint: *//')
  # On its own: the bash of a Mac takes the quotes and braces of an awk inside a printf apart.
  used=$(awk -v s=$((b - a)) 'BEGIN { printf "%.1f", s / 30 }')
  say "$(printf '%-18s memory %-10s processor %s%%' "$1" "${memory:-unknown}" "$used")"
  over "$pid"
}
say "Rillune $version on $(sysctl -n machdep.cpu.brand_string), macOS $(sw_vers -productVersion)"
dark='"color_mode":"Dark"'
measure main-rest --slim "$dark"
measure main-playing --slim "$dark" RILLUNE_PLAY=1
measure columns-rest --slim "$dark,\"theme\":\"Columns\""
measure columns-playing --slim "$dark,\"theme\":\"Columns\"" RILLUNE_PLAY=1
measure classic-rest --lite "$dark"
measure classic-playing --lite "$dark" RILLUNE_PLAY=1

# The pictures the app takes of itself: every page, dark and light. It closes when it has them.
pages() { # name settings variable
  library "$2"; mkdir -p "$out/$1"
  env "${alone[@]}" RILLUNE_DATA_DIR="$data" "$3=$out/$1" "$exe" --slim "$songs" > "$out/$1.log" 2>&1 & pid=$!
  for _ in $(seq 1 240); do kill -0 "$pid" 2>/dev/null || break; sleep 1; done
  over "$pid"
  n=$(find "$out/$1" -name '*.png' | wc -l | tr -d ' ')
  if [ "$n" -gt 0 ]; then say "$1: $n pictures"; else bad "$1: no pictures"; fi
}
pages pages "$dark" RILLUNE_SLIM_SHOTS
pages columns "$dark,\"theme\":\"Columns\"" RILLUNE_COLUMNS_SHOTS

# Quit as the menu and the Dock do it: the system ends the program, which has to have kept the
# queue by then, and how far its song was: before, it stands at the beginning.
quits() { # name edition
  library "$dark"
  open -n -a "$app" --env RILLUNE_DATA_DIR="$data" --env RILLUNE_MUTE=1 --env RILLUNE_NO_SYSTEM=1 --env RILLUNE_PLAY=1 --args "$2" "$songs"
  sleep 20
  pid=$(pgrep -nx rillune)
  if [ -z "$pid" ]; then bad "$1 did not open from its bundle"; return; fi
  osascript -e "tell application \"$app\" to quit" 2>&1 | tee -a "$said"
  for _ in $(seq 1 15); do kill -0 "$pid" 2>/dev/null || break; sleep 1; done
  if kill -0 "$pid" 2>/dev/null; then bad "$1 did not quit when asked"; over "$pid"; return; fi
  kept=$(sqlite3 "$data/library.sqlite" "SELECT data FROM state WHERE key='queue';" | python3 -c '
import json, sys
text = sys.stdin.read().strip()
q = json.loads(text) if text else {}
print(len(q.get("tracks", [])), round(q.get("position", 0), 1))')
  if python3 -c 'import sys; sys.exit(not (int(sys.argv[1]) == 3 and float(sys.argv[2]) > 1))' $kept; then say "$1: after Quit the queue and its place are kept (songs, second: $kept)"; else bad "$1: Quit kept no place in the song (songs, second: $kept)"; fi
}
# Not on a person's own Mac: the Rillune that is asked to quit might be theirs.
if [ -n "${CI:-}" ]; then
  quits main-quit --slim
  quits classic-quit --lite
fi

say "things not right: $wrong"
exit $((wrong > 0))

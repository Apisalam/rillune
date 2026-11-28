#!/usr/bin/env bash
# How much the app holds, read from the kernel rather than guessed at. Each scenario is a
# fresh process, and two of them run over the same library — once with a picture for every
# song, once with none — so the cost of the pictures can be read off the difference.
set -u
here=$(cd "$(dirname "$0")/.." && pwd)
cd "$here" || exit 1
export CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-$HOME/.cache/rillune-target}
export PATH=$HOME/.cargo/bin:$PATH
export XDG_RUNTIME_DIR=${XDG_RUNTIME_DIR:-/run/user/$(id -u)}
export WAYLAND_DISPLAY=${WAYLAND_DISPLAY:-wayland-0}
export WINIT_UNIX_BACKEND=wayland
build=${BUILD:-release}
binary="$CARGO_TARGET_DIR/$build/rillune"
[ -x "$binary" ] || { echo "missing $binary; build it first"; exit 1; }
mkdir -p evidence
data=$(mktemp -d)
plain="$data/plain"
mkdir -p "$data/covers" "$plain"

tracks=${TRACKS:-400}
python3 - "$data" "$tracks" <<'PY'
import json, os, sqlite3, sys
from PIL import Image

data, tracks = sys.argv[1], int(sys.argv[2])
covers = os.path.join(data, "covers")

schema = """
CREATE TABLE tracks(id TEXT PRIMARY KEY,title TEXT,artist TEXT,album TEXT,local INTEGER,modified INTEGER,data TEXT);
CREATE TABLE state(key TEXT PRIMARY KEY,data TEXT);
CREATE TABLE playlists(id INTEGER PRIMARY KEY,name TEXT UNIQUE,tracks TEXT);
CREATE TABLE history(id TEXT PRIMARY KEY,played INTEGER,count INTEGER DEFAULT 0,skips INTEGER DEFAULT 0);
"""


def library(path, with_covers):
    connection = sqlite3.connect(os.path.join(path, "library.sqlite"))
    connection.executescript(schema)
    for index in range(tracks):
        track_id = f"seed-{index}"
        track = {
            "id": track_id,
            "title": f"Song {index:04d}",
            "artist": f"Artist {index % 30}",
            "album": f"Record {index % 10}",
            "source": "Local",
            "location": f"/music/Song {index:04d}.flac",
            "duration": 210.0,
            "codec": "FLAC",
            "bitrate": 900_000,
            "sample_rate": 44_100,
            "bit_depth": 24,
            "liked": index % 2 == 0,
            "blocked": False,
            "modified": 1_700_000_000 + index,
        }
        if with_covers:
            picture = os.path.join(covers, f"{track_id}.png")
            colour = (index % 256, (index * 7) % 256, (index * 13) % 256)
            Image.new("RGB", (640, 640), colour).save(picture)
            # The cache keeps a small version of the same picture for rows and lists.
            Image.new("RGB", (192, 192), colour).save(
                os.path.join(covers, f"{track_id}-small.png")
            )
            track["cover"] = picture
        connection.execute(
            "INSERT INTO tracks VALUES(?,?,?,?,?,?,?)",
            (
                track["id"],
                track["title"],
                track["artist"],
                track["album"],
                1,
                track["modified"],
                json.dumps(track),
            ),
        )
    queue = {
        "tracks": [f"seed-{i}" for i in range(20)],
        "index": 0,
        "shuffle": False,
        "repeat": "off",
    }
    connection.execute("INSERT INTO state VALUES('queue',?)", (json.dumps(queue),))
    connection.commit()
    connection.close()


library(data, True)
library(os.path.join(data, "plain"), False)
PY

run() {
  local dir=$data label
  if [ -d "$1" ]; then dir=$1; shift; fi
  label=$1
  shift
  env RILLUNE_OFFLINE=1 RILLUNE_DATA_DIR="$dir" RILLUNE_STATE="$dir/$label.json" "$@" \
    timeout 30 "$binary" >"$dir/$label.log" 2>&1
  printf '%-14s exit=%s log=%s\n' "$label" "$?" "$(wc -c <"$dir/$label.log")"
}
run home RILLUNE_WINDOW=1440x900
run library RILLUNE_PAGE=library RILLUNE_WINDOW=1440x900
run "$plain" library-plain RILLUNE_PAGE=library RILLUNE_WINDOW=1440x900
run artists RILLUNE_PAGE=artists RILLUNE_WINDOW=1440x900
run liked RILLUNE_PAGE=liked RILLUNE_WINDOW=1440x900
run settings RILLUNE_SETTINGS=1 RILLUNE_WINDOW=1440x900
run karaoke RILLUNE_KARAOKE=1 RILLUNE_WINDOW=1440x900
run mini RILLUNE_MINI=1
run search RILLUNE_PAGE=search RILLUNE_QUERY="Song 0" RILLUNE_PROBE_SETTLED=1 RILLUNE_WINDOW=1440x900

python3 - "$build" "$tracks" "$data" <<'PY' > evidence/memory.json
import json, os, sys
build, tracks, data = sys.argv[1], int(sys.argv[2]), sys.argv[3]
plain = os.path.join(data, "plain")
labels = {
    "home": data,
    "library": data,
    "library-plain": plain,
    "artists": data,
    "liked": data,
    "settings": data,
    "karaoke": data,
    "mini": data,
    "search": data,
}
memory, logs, state = {}, {}, {}
for label, where in labels.items():
    path = os.path.join(where, f"{label}.json")
    entry = json.load(open(path)) if os.path.exists(path) else {}
    memory[label] = entry.get("memory") or {}
    state[label] = {key: entry.get(key) for key in ("page", "rows", "total", "results")}
    logs[label] = open(os.path.join(where, f"{label}.log")).read().strip()
residents = {label: memory[label].get("residentKb", 0) for label in labels if memory[label]}
worst = max(residents.values()) if residents else 0
peak = max((memory[label].get("peakKb", 0) for label in labels if memory[label]), default=0)
# The window itself costs about 340 MB on this machine and driver before a single song is
# read; that belongs to the GPU backend and is not ours to trim. What is ours is what a
# library adds on top of it, so that is what is held to a number.
ceiling = int(os.environ.get("RSS_CEILING_KB", "420000"))
artwork = residents.get("library", 0) - residents.get("library-plain", 0)
checks = {
    "everyScenarioReported": all(memory[label] for label in labels),
    "nothingRunsAway": bool(residents) and worst < ceiling and peak < ceiling,
    "theLibraryWasReallyRead": (state["library"].get("total") or 0) == tracks,
    "fourHundredPicturesCostUnder30Mb": 0 <= artwork < 30_000,
    "everyRunClean": all(log == "" for log in logs.values()),
}
print(json.dumps({
    "build": build,
    "seededTracks": tracks,
    "ceilingKb": ceiling,
    "memory": memory,
    "state": state,
    "worstResidentKb": worst,
    "worstPeakKb": peak,
    "artworkOverheadKb": artwork,
    "checks": checks,
    "logs": {label: log[:200] for label, log in logs.items()},
}, indent=1))
PY
status=$?
rm -rf "$data"
python3 - <<'PY'
import json, sys
report = json.load(open('evidence/memory.json'))
for label, memory in report['memory'].items():
    print("%-14s resident %7s kB  peak %7s kB" % (label, memory.get('residentKb'), memory.get('peakKb')))
print("ceiling %s kB, worst resident %s kB, worst peak %s kB, 400 pictures cost %s kB" % (
    report['ceilingKb'], report['worstResidentKb'], report['worstPeakKb'],
    report['artworkOverheadKb']))
bad = [name for name, held in report['checks'].items() if not held]
if bad:
    sys.exit('memory checks that did not hold: ' + ', '.join(bad))
PY
[ $? = 0 ] || status=1
echo "exit=$status"
exit $status

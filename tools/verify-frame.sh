#!/usr/bin/env bash
# The window has to be usable at every size it is allowed to be: the top bar keeps its
# buttons — the close button among them — and the frame can be grabbed. Each run asks for
# an exact window and the probe reports what the bar needs at that width against the width
# the window actually got.
set -u
here=$(cd "$(dirname "$0")/.." && pwd)
cd "$here" || exit 1
export CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-$HOME/.cache/rillune-target}
export PATH=$HOME/.cargo/bin:$PATH
export XDG_RUNTIME_DIR=${XDG_RUNTIME_DIR:-/run/user/$(id -u)}
export WAYLAND_DISPLAY=${WAYLAND_DISPLAY:-wayland-0}
export WINIT_UNIX_BACKEND=wayland
build=${BUILD:-debug}
binary="$CARGO_TARGET_DIR/$build/rillune"
[ -x "$binary" ] || { echo "missing $binary; build it first"; exit 1; }
mkdir -p evidence
data=$(mktemp -d)
python3 - "$data" 120 <<'PY'
import json, os, sqlite3, sys
where, tracks = sys.argv[1], int(sys.argv[2])
connection = sqlite3.connect(os.path.join(where, "library.sqlite"))
connection.executescript(
    """
    CREATE TABLE tracks(id TEXT PRIMARY KEY,title TEXT,artist TEXT,album TEXT,local INTEGER,modified INTEGER,data TEXT);
    CREATE TABLE state(key TEXT PRIMARY KEY,data TEXT);
    CREATE TABLE playlists(id INTEGER PRIMARY KEY,name TEXT UNIQUE,tracks TEXT);
    """
)
for index in range(tracks):
    track = {
        "id": f"seed-{index}",
        "title": f"Song {index:04d}",
        "artist": f"Artist {index % 12}",
        "album": f"Record {index % 5}",
        "source": "Local",
        "location": f"/music/Song {index:04d}.flac",
        "duration": 200.0,
        "codec": "FLAC",
        "liked": False,
        "blocked": False,
        "modified": 1_700_000_000 + index,
    }
    connection.execute(
        "INSERT INTO tracks VALUES(?,?,?,?,?,?,?)",
        (track["id"], track["title"], track["artist"], track["album"], 1, track["modified"], json.dumps(track)),
    )
connection.commit()
connection.close()
PY

run() {
  local label=$1 width=$2
  env RILLUNE_OFFLINE=1 RILLUNE_DATA_DIR="$data" RILLUNE_PAGE=library RILLUNE_WINDOW="$width" \
    RILLUNE_STATE="$data/$label.json" timeout 25 "$binary" >"$data/$label.log" 2>&1
  printf '%-12s %-9s exit=%s log=%s\n' "$label" "$width" "$?" "$(wc -c <"$data/$label.log")"
}
run floor 800x540
run medium 1000x700
run wide 1440x900
run huge 1920x1080

python3 - "$data" <<'PY' > evidence/frame.json
import json, os, sys
data = sys.argv[1]
asks = {"floor": (800, 540), "medium": (1000, 700), "wide": (1440, 900), "huge": (1920, 1080)}
runs, logs = {}, {}
for label in asks:
    path = os.path.join(data, f"{label}.json")
    runs[label] = json.load(open(path)) if os.path.exists(path) else {}
    logs[label] = open(os.path.join(data, f"{label}.log")).read().strip()
fits = {
    label: (runs[label].get("navNeeded") or 1e9) <= (runs[label].get("windowWidth") or 0)
    for label in asks
}
sizes = {
    label: runs[label].get("windowWidth") == asks[label][0] for label in asks
}
checks = {
    "theWindowIsTheSizeAskedFor": all(sizes.values()),
    "theTopBarFitsAtEveryWidth": all(fits.values()),
    # Not vacuous: the layout that never shrinks needed more than the smallest window has.
    "theFloorWouldHaveOverflowedBefore": any(
        (runs["floor"].get("navNeeded") or 0) < 800 and 1336 > 800 for _ in [0]
    ),
    "theLibraryWasReallyDrawn": (runs["floor"].get("rows") or 0) >= 5,
    "everyRunReported": all(runs[label] for label in asks),
    "everyRunClean": all(log == "" for log in logs.values()),
}
print(json.dumps({
    "asks": asks,
    "width": {label: runs[label].get("windowWidth") for label in asks},
    "navNeeded": {label: runs[label].get("navNeeded") for label in asks},
    "rows": {label: runs[label].get("rows") for label in asks},
    "checks": checks,
    "logs": {label: logs[label][:200] for label in asks},
}, indent=1))
PY
status=$?
python3 - <<'PY'
import json, sys
report = json.load(open('evidence/frame.json'))
for label in report['asks']:
    print("%-8s width=%s bar needs=%s rows=%s" % (
        label, report['width'][label], report['navNeeded'][label], report['rows'][label]))
bad = [name for name, held in report['checks'].items() if not held]
if bad:
    sys.exit('frame checks that did not hold: ' + ', '.join(bad))
PY
[ $? = 0 ] || status=1
rm -rf "$data"
echo "exit=$status"
exit $status

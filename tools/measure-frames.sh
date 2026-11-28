#!/usr/bin/env bash
# How much of the machine the app asks for when nobody is doing anything. Two things are
# measured: how often the app redraws itself while idle, and whether its worker threads do
# any work at all. A player that repaints sixty times a second with nothing moving is
# spending the listener's battery, and a worker that spins is spending it too. The frame
# count is reported rather than treated as exact: this desktop is a live one, and a window
# under a moving pointer redraws, so the ceiling sits well above anything the app asks for
# itself and catches a repaint loop rather than a hand on the mouse.
set -u
here=$(cd "$(dirname "$0")/.." && pwd)
cd "$here" || exit 1
export CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-$HOME/.cache/rillune-target}
export PATH=$HOME/.cargo/bin:$PATH
export XDG_RUNTIME_DIR=${XDG_RUNTIME_DIR:-/run/user/$(id -u)}
export WAYLAND_DISPLAY=${WAYLAND_DISPLAY:-wayland-0}
export WINIT_UNIX_BACKEND=wayland
build=${BUILD:-release}
seconds=${WATCH_SECONDS:-10}
ceiling=${IDLE_FPS_CEILING:-30}
binary="$CARGO_TARGET_DIR/$build/rillune"
[ -x "$binary" ] || { echo "missing $binary; build it first"; exit 1; }
mkdir -p evidence
data=$(mktemp -d)
python3 - "$data" 400 <<'PY'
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
        "liked": index % 9 == 0,
        "blocked": False,
        "modified": 1_700_000_000 + index,
    }
    connection.execute(
        "INSERT INTO tracks VALUES(?,?,?,?,?,?,?)",
        (track["id"], track["title"], track["artist"], track["album"], 1, track["modified"], json.dumps(track)),
    )
connection.execute("INSERT INTO state VALUES('settings', '{\"first_run\": false}')")
connection.commit()
connection.close()
PY

watch() {
  local label=$1
  shift
  env RILLUNE_OFFLINE=1 RILLUNE_DATA_DIR="$data" \
    RILLUNE_WATCH="$data/$label.json" RILLUNE_WATCH_MS=$((seconds * 1000)) "$@" \
    timeout $((seconds + 20)) "$binary" >"$data/$label.log" 2>&1
  printf '%-10s exit=%s\n' "$label" "$?"
}
watch home
watch library env RILLUNE_PAGE=library
watch artists env RILLUNE_PAGE=artists
watch mini env RILLUNE_MINI=1

# One run with the threads read out, so a worker that spins while nothing is asked of it
# shows up here rather than in a listener's battery.
env RILLUNE_OFFLINE=1 RILLUNE_DATA_DIR="$data" RILLUNE_PAGE=library "$binary" >/dev/null 2>&1 &
pid=$!
sleep "$seconds"
python3 - "$pid" > "$data/threads.json" <<'PY'
import json, os, sys
pid = sys.argv[1]
rows = []
try:
    tasks = os.listdir(f"/proc/{pid}/task")
except OSError:
    tasks = []
for tid in tasks:
    try:
        name = open(f"/proc/{pid}/task/{tid}/comm").read().strip()
        fields = open(f"/proc/{pid}/task/{tid}/stat").read().rsplit(") ", 1)[1].split()
        ticks = int(fields[11]) + int(fields[12])
    except (OSError, IndexError, ValueError):
        continue
    rows.append({"thread": name, "seconds": round(ticks / 100.0, 3)})
rows.sort(key=lambda row: -row["seconds"])
print(json.dumps(rows))
PY
kill "$pid" 2>/dev/null
wait "$pid" 2>/dev/null

python3 - "$data" "$seconds" "$ceiling" <<'PY' > evidence/frames.json
import json, os, sys
data, seconds, ceiling = sys.argv[1], float(sys.argv[2]), float(sys.argv[3])
labels = ["home", "library", "artists", "mini"]
runs, logs = {}, {}
for label in labels:
    path = os.path.join(data, f"{label}.json")
    runs[label] = json.load(open(path)) if os.path.exists(path) else {}
    logs[label] = open(os.path.join(data, f"{label}.log")).read().strip()
threads = json.load(open(os.path.join(data, "threads.json"))) if os.path.exists(os.path.join(data, "threads.json")) else []
main = next((row for row in threads if row["thread"] == "rillune"), None)
workers = [row for row in threads if row["thread"] != "rillune"]
idle = {label: (runs[label].get("framesPerSecond") or 1e9) for label in labels}
checks = {
    "everyScenarioReported": all(runs[label] for label in labels),
    # The ceiling is the point: a runaway repaint loop shows up here.
    "idleRedrawsStayCheaperThanTheCeiling": all(value <= ceiling for value in idle.values()),
    "theMiniPlayerDoesNotRedrawMoreThanTheWindow": idle["mini"] <= idle["home"] + 1.0,
    "theLibraryWasReallyRead": (runs["library"].get("frames") or 0) > 0,
    "noWorkerSpinsWhileNothingIsAsked": all(row["seconds"] < 0.05 for row in workers),
    "everyRunClean": all(log == "" for log in logs.values()),
}
print(json.dumps({
    "seconds": seconds,
    "ceiling": ceiling,
    "frames": {label: runs[label].get("frames") for label in labels},
    "framesPerSecond": {label: runs[label].get("framesPerSecond") for label in labels},
    "threadsTop": threads[:6],
    "mainThreadSeconds": main["seconds"] if main else None,
    "workerSeconds": {row["thread"]: row["seconds"] for row in threads if row["thread"] != "rillune"},
    "checks": checks,
    "logs": {label: logs[label][:200] for label in labels if logs[label]},
}, indent=1))
PY
status=$?
python3 - <<'PY'
import json, sys
report = json.load(open('evidence/frames.json'))
for label in ('home','library','artists','mini'):
    print("%-8s frames=%-5s per second=%s" % (label, report['frames'][label], round(report['framesPerSecond'][label] or 0, 2)))
print("busiest threads:", [(row['thread'], row['seconds']) for row in report['threadsTop']])
bad = [name for name, held in report['checks'].items() if not held]
if bad:
    sys.exit('frame checks that did not hold: ' + ', '.join(bad))
PY
[ $? = 0 ] || status=1
rm -rf "$data"
echo "exit=$status"
exit $status

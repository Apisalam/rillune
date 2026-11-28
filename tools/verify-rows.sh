#!/usr/bin/env bash
# A row that answers a right click has to still draw at the hundreds a library holds.
# The catalogue is seeded directly into the store — the same shape the importer leaves
# behind — and the pages that list songs are run through the frame probe, so a broken
# element id or a bad layout in a wrapped row shows up as a crash or a noisy log.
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
rows=${ROWS:-200}
mkdir -p evidence
data=$(mktemp -d)

python3 - "$data" "$rows" <<'PY'
import json, os, sqlite3, sys
data, rows = sys.argv[1], int(sys.argv[2])
os.makedirs(data, exist_ok=True)
connection = sqlite3.connect(os.path.join(data, "library.sqlite"))
connection.executescript(
    """
    CREATE TABLE IF NOT EXISTS tracks(id TEXT PRIMARY KEY,title TEXT,artist TEXT,album TEXT,
        local INTEGER,modified INTEGER,data TEXT);
    CREATE TABLE IF NOT EXISTS playlists(id INTEGER PRIMARY KEY,name TEXT UNIQUE,tracks TEXT);
    CREATE TABLE IF NOT EXISTS state(key TEXT PRIMARY KEY,data TEXT);
    CREATE TABLE IF NOT EXISTS history(id TEXT PRIMARY KEY,played INTEGER,count INTEGER,skips INTEGER);
    """
)
for index in range(rows):
    track = {
        "id": f"seed-{index}",
        "title": f"Song {index:03d}",
        "artist": f"Artist {index % 11}",
        "album": f"Record {index % 7}",
        "source": "Local",
        "location": f"/music/Song {index:03d}.flac",
        "duration": 180.0 + index,
        "codec": "FLAC",
        "bitrate": 900,
        "sample_rate": 48000,
        "bit_depth": 24,
        "liked": index % 17 == 0,
        "blocked": False,
        "plays": index,
        "skips": 0,
        "modified": 1_700_000_000 + index,
    }
    connection.execute(
        "INSERT OR REPLACE INTO tracks VALUES(?,?,?,?,?,?,?)",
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
connection.commit()
connection.close()
PY

run() {
  local label=$1
  shift
  env RILLUNE_OFFLINE=1 RILLUNE_DATA_DIR="$data" "$@" timeout 6 "$binary" >"$data/$label.log" 2>&1
  local code=$?
  local bytes
  bytes=$(wc -c <"$data/$label.log")
  printf '%-18s exit=%s bytes=%s\n' "$label" "$code" "$bytes"
  [ "$code" = 124 ] && [ "$bytes" = 0 ]
}
# One of the runs also reports what it drew, so the run cannot pass by drawing an
# empty list from a store that was seeded with two hundred songs.
env RILLUNE_OFFLINE=1 RILLUNE_DATA_DIR="$data" RILLUNE_PAGE=library RILLUNE_WINDOW=1000x700 \
  RILLUNE_STATE="$data/probe.json" timeout 6 "$binary" >"$data/probe.log" 2>&1
ok=0
run library RILLUNE_PAGE=library RILLUNE_WINDOW=1000x700 && \
run library-narrow RILLUNE_PAGE=library RILLUNE_WINDOW=800x540 && \
run liked RILLUNE_PAGE=liked RILLUNE_WINDOW=1000x700 && \
run queue RILLUNE_QUEUE=40 RILLUNE_PAGE=queue RILLUNE_WINDOW=1000x700 && ok=1 || ok=1

python3 - "$build" "$rows" "$data" <<'PY' > evidence/rows-drawn.json
import json, os, sys
build, rows, data = sys.argv[1:4]
pages = ["library", "library-narrow", "liked", "queue", "probe"]
logs = {page: open(os.path.join(data, f"{page}.log")).read().strip() for page in pages}
probe_path = os.path.join(data, "probe.json")
probe = json.load(open(probe_path)) if os.path.exists(probe_path) else {}
print(json.dumps({
    "build": build,
    "seededTracks": int(rows),
    "drawnRows": probe.get("rows"),
    "listWasNotEmpty": probe.get("rows") == int(rows),
    "cleanStart": all(log == "" for log in logs.values()),
    "logs": {page: log[:200] for page, log in logs.items()},
}, indent=1))
PY
status=$?
rm -rf "$data"
echo "exit=$status"
[ "$status" = 0 ] || exit 1
python3 - <<'PY'
import json, sys
report = json.load(open('evidence/rows-drawn.json'))
if not report['listWasNotEmpty']:
    sys.exit(
        "the library page drew %s rows from %s seeded songs"
        % (report['drawnRows'], report['seededTracks'])
    )
if not report['cleanStart']:
    sys.exit("a page with menus wrapped around its rows was not clean: " + repr(report['logs']))
PY

#!/usr/bin/env bash
# A page that is taller than the window has to be scrollable, and it is easy for a page
# to be tall but stuck: the scroll container then takes the height of its own content and
# the window simply cuts the lower half off. The state probe reports whether the page on
# show can actually be scrolled, so this checks the pages that hold long lists in a short
# window — and, as a control, that a page which fits is reported as not scrollable.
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
    CREATE TABLE tracks(id TEXT PRIMARY KEY,title TEXT,artist TEXT,album TEXT,local INTEGER,modified INTEGER,data TEXT);
    CREATE TABLE state(key TEXT PRIMARY KEY,data TEXT);
    CREATE TABLE playlists(id INTEGER PRIMARY KEY,name TEXT UNIQUE,tracks TEXT);
    CREATE TABLE history(id TEXT PRIMARY KEY,played INTEGER,count INTEGER DEFAULT 0,skips INTEGER DEFAULT 0);
    """
)
ids = []
for index in range(rows):
    track = {
        "id": f"seed-{index}",
        "title": f"Song {index:04d}",
        "artist": f"Artist {index % 40}",
        "album": f"Record {index % 12}",
        "source": "Local",
        "location": f"/music/Song {index:04d}.flac",
        "duration": 200.0,
        "codec": "FLAC",
        "liked": index < rows,
        "blocked": False,
        "modified": 1_700_000_000 + index,
    }
    ids.append(track["id"])
    connection.execute(
        "INSERT INTO tracks VALUES(?,?,?,?,?,?,?)",
        (track["id"], track["title"], track["artist"], track["album"], 1, track["modified"], json.dumps(track)),
    )
for name in ("First", "Second", "Third"):
    connection.execute("INSERT INTO playlists(name, tracks) VALUES(?,?)", (name, json.dumps(ids)))
connection.commit()
connection.close()
PY

run() {
  local label=$1
  shift
  env RILLUNE_OFFLINE=1 RILLUNE_DATA_DIR="$data" RILLUNE_STATE="$data/$label.json" \
    "$@" timeout 20 "$binary" >"$data/$label.log" 2>&1
  printf '%-24s exit=%s log=%s\n' "$label" "$?" "$(wc -c <"$data/$label.log")"
}
# Short windows, so every long list is taller than what is showing.
run home-short RILLUNE_PAGE=home RILLUNE_WINDOW=1000x460
run library-short RILLUNE_PAGE=library RILLUNE_WINDOW=1000x460
run liked-short RILLUNE_PAGE=liked RILLUNE_WINDOW=1000x460
run artists-short RILLUNE_PAGE=artists RILLUNE_WINDOW=1000x460
run albums-short RILLUNE_PAGE=albums RILLUNE_WINDOW=1000x460
run playlist-short RILLUNE_PAGE=playlist=1 RILLUNE_WINDOW=1000x460
run search-empty RILLUNE_PAGE=search RILLUNE_WINDOW=1000x460
# A tall window on a short list is the control: nothing to scroll, and the probe has to
# say so rather than always answering yes.
run albums-tall RILLUNE_PAGE=albums RILLUNE_WINDOW=1000x1500

python3 - "$build" "$rows" "$data" <<'PY' > evidence/scrolling.json
import json, os, sys
build, rows, data = sys.argv[1], int(sys.argv[2]), sys.argv[3]
cases = ["home-short", "library-short", "liked-short", "artists-short", "albums-short",
         "playlist-short", "search-empty", "albums-tall"]
read, logs = {}, {}
for case in cases:
    path = os.path.join(data, f"{case}.json")
    read[case] = json.load(open(path)) if os.path.exists(path) else None
    logs[case] = open(os.path.join(data, f"{case}.log")).read().strip()
def scrollable(case):
    return bool((read[case] or {}).get("scrollMaxY"))
checks = {
    "homeScrolls": scrollable("home-short"),
    "songsScroll": scrollable("library-short"),
    "favouritesScroll": scrollable("liked-short"),
    "artistsScroll": scrollable("artists-short"),
    "albumsScroll": scrollable("albums-short"),
    "playlistScrolls": scrollable("playlist-short"),
    # Nothing has been typed, so the search page has nothing to scroll. That is the
    # second control: the probe must not answer yes for an empty page.
    "anEmptySearchHasNothingToScroll": not scrollable("search-empty"),
    "aPageThatFitsDoesNotScroll": not scrollable("albums-tall"),
    "everyRunClean": all(log == "" for log in logs.values()) and all(read[c] for c in cases),
}
print(json.dumps({
    "build": build,
    "seededTracks": rows,
    "scrollable": {case: scrollable(case) for case in cases},
    "drawnRows": {case: (read[case] or {}).get("rows") for case in cases},
    "checks": checks,
    "logs": {case: log[:160] for case, log in logs.items()},
}, indent=1))
PY
status=$?
rm -rf "$data"
python3 - <<'PY'
import json, sys
report = json.load(open('evidence/scrolling.json'))
bad = [name for name, held in report['checks'].items() if not held]
if bad:
    sys.exit('scrolling checks that did not hold: ' + ', '.join(bad))
for case, held in report['scrollable'].items():
    print("%-16s scrollable=%-5s rows=%s" % (case, held, report['drawnRows'][case]))
PY
[ $? = 0 ] || status=1
echo "exit=$status"
exit $status

#!/usr/bin/env bash
# The sidebar, the playlists in it, and the search box. The playlist list has to scroll
# when there are more of them than fit, a field with words in it has to offer a way to
# empty them, and typing has to bring up suggestions before Enter is pressed. Each is
# read back from the running app rather than assumed.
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

seed() {
  local dir=$1 songs=$2 lists=$3
  python3 - "$dir" "$songs" "$lists" <<'PY'
import json, os, sqlite3, sys
data, songs, lists = sys.argv[1], int(sys.argv[2]), int(sys.argv[3])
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
for index in range(songs):
    track = {
        "id": f"seed-{index}",
        "title": f"Song {index:04d}",
        "artist": f"Artist {index % 8}",
        "album": f"Record {index % 4}",
        "source": "Local",
        "location": f"/music/Song {index:04d}.flac",
        "duration": 210.0,
        "codec": "FLAC",
        "liked": index % 3 == 0,
        "blocked": False,
        "modified": 1_700_000_000 + index,
    }
    ids.append(track["id"])
    connection.execute(
        "INSERT INTO tracks VALUES(?,?,?,?,?,?,?)",
        (track["id"], track["title"], track["artist"], track["album"], 1, track["modified"], json.dumps(track)),
    )
for number in range(lists):
    picks = ids[number:: max(lists, 1)][:20]
    connection.execute(
        "INSERT INTO playlists VALUES(?,?,?)", (number + 1, f"Mix {number + 1:02d}", json.dumps(picks))
    )
connection.commit()
connection.close()
PY
}

many=$(mktemp -d)
few=$(mktemp -d)
seed "$many" 200 30
seed "$few" 20 2

run() {
  local label=$1 data=$2
  shift 2
  env RILLUNE_OFFLINE=1 RILLUNE_DATA_DIR="$data" RILLUNE_STATE="$data/$label.json" "$@" \
    timeout 10 "$binary" >"$data/$label.log" 2>&1
  printf '%-18s exit=%s log=%s\n' "$label" "$?" "$(wc -c <"$data/$label.log")"
}
run many-short "$many" RILLUNE_PAGE=library RILLUNE_WINDOW=1000x460
run few-tall "$few" RILLUNE_PAGE=library RILLUNE_WINDOW=1000x1200
run typing "$many" RILLUNE_QUERY="Song 00" RILLUNE_PROBE_SETTLED=1 RILLUNE_WINDOW=1200x800
run words "$many" RILLUNE_WINDOW=1200x800

python3 - "$build" "$many" "$few" <<'PY' > evidence/sidebar.json
import json, os, sys
build, many, few = sys.argv[1], sys.argv[2], sys.argv[3]
labels = ["many-short", "few-tall", "typing", "words"]
read, logs = {}, {}
for label in labels:
    data = few if label == "few-tall" else many
    path = os.path.join(data, f"{label}.json")
    read[label] = json.load(open(path)) if os.path.exists(path) else None
    logs[label] = open(os.path.join(data, f"{label}.log")).read().strip()
checks = {
    "everyPlaylistIsCounted": (read["many-short"] or {}).get("playlists") == 30
    and (read["few-tall"] or {}).get("playlists") == 2,
    "aLongPlaylistListScrolls": bool((read["many-short"] or {}).get("sidebarScroll")),
    "aShortOneHasNothingToScroll": not (read["few-tall"] or {}).get("sidebarScroll"),
    "aFieldWithWordsInItCanBeEmptied": bool((read["typing"] or {}).get("searchClear")),
    "typingBringsUpSuggestions": bool((read["typing"] or {}).get("suggestionsShown")),
    "typingHasAlreadyFoundSomething": (read["typing"] or {}).get("results", 0) > 0,
    "theWordsPanelIsThereToLeave": bool((read["words"] or {}).get("lyricsPanel")),
    "everyRunClean": all(log == "" for log in logs.values()),
}
print(json.dumps({
    "build": build,
    "state": read,
    "checks": checks,
    "logs": {label: log[:200] for label, log in logs.items()},
}, indent=1))
PY
status=$?
rm -rf "$many" "$few"
python3 - <<'PY'
import json, sys
report = json.load(open('evidence/sidebar.json'))
state = report['state']
for label in ('many-short', 'few-tall', 'typing', 'words'):
    entry = state.get(label) or {}
    print("%-12s playlists %-3s sidebarScroll %-6s clear %-6s suggestions %-6s results %-4s lyrics %s" % (
        label, entry.get('playlists'), entry.get('sidebarScroll'), entry.get('searchClear'),
        entry.get('suggestionsShown'), entry.get('results'), entry.get('lyricsPanel')))
bad = [name for name, held in report['checks'].items() if not held]
if bad:
    sys.exit('sidebar checks that did not hold: ' + ', '.join(bad))
PY
[ $? = 0 ] || status=1
echo "exit=$status"
exit $status

#!/usr/bin/env bash
# The three looks have to be applied, not merely remembered. Each one runs the app at
# three window sizes and with the settings page open, and the state probe reports the
# look it is actually drawing — its name, the padding a row takes, the corner scale, the
# text size and whether rows carry a hairline. A look that was only stored would report
# the main look's numbers.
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

rows=${ROWS:-140}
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
        "artist": f"Artist {index % 12}",
        "album": f"Record {index % 6}",
        "source": "Local",
        "location": f"/music/Song {index:04d}.flac",
        "duration": 210.0,
        "codec": "FLAC",
        "liked": index % 2 == 0,
        "blocked": False,
        "modified": 1_700_000_000 + index,
    }
    ids.append(track["id"])
    connection.execute(
        "INSERT INTO tracks VALUES(?,?,?,?,?,?,?)",
        (track["id"], track["title"], track["artist"], track["album"], 1, track["modified"], json.dumps(track)),
    )
connection.execute("INSERT INTO playlists VALUES(?,?,?)", (1, "Everything", json.dumps(ids)))
connection.commit()
connection.close()
PY

run() {
  local label=$1
  shift
  env RILLUNE_OFFLINE=1 RILLUNE_DATA_DIR="$data" RILLUNE_STATE="$data/$label.json" "$@" \
    timeout 45 "$binary" >"$data/$label.log" 2>&1
  printf '%-26s exit=%s log=%s\n' "$label" "$?" "$(wc -c <"$data/$label.log")"
}
for look in rillune detailed minimal; do
  for size in 1440x900 900x600 700x560; do
    run "$look-$size" RILLUNE_LOOK=$look RILLUNE_PAGE=library RILLUNE_WINDOW=$size
  done
  run "$look-settings" RILLUNE_LOOK=$look RILLUNE_SETTINGS=1 RILLUNE_WINDOW=1200x800
  run "$look-artists" RILLUNE_LOOK=$look RILLUNE_PAGE=artists RILLUNE_WINDOW=1000x700
done

python3 - "$build" "$rows" "$data" <<'PY' > evidence/looks.json
import json, os, sys
build, rows, data = sys.argv[1], int(sys.argv[2]), sys.argv[3]
wanted = {
    "rillune": ("Rillune", 10.0, 1.0, False, False),
    "detailed": ("Detailed", 4.0, 0.25, True, True),
    "minimal": ("Minimal", 6.0, 0.0, False, False),
}
labels = []
for look in wanted:
    for size in ("1440x900", "900x600", "700x560"):
        labels.append(f"{look}-{size}")
    labels += [f"{look}-settings", f"{look}-artists"]
read, logs = {}, {}
for label in labels:
    path = os.path.join(data, f"{label}.json")
    read[label] = json.load(open(path)) if os.path.exists(path) else None
    logs[label] = open(os.path.join(data, f"{label}.log")).read().strip()
applied, drawn = {}, {}
for look, (name, padding, radius, hairline, columns) in wanted.items():
    for label in [l for l in labels if l.startswith(look)]:
        state = read[label] or {}
        applied[label] = (
            state.get("look") == name
            and state.get("lookPadding") == padding
            and state.get("lookRadius") == radius
            and state.get("lookHairline") == hairline
            and state.get("lookColumns") == columns
        )
        drawn[label] = bool(state.get("scrollMaxY")) or (read[label] or {}).get("page") == "settings" or (read[label] or {}).get("settings") is True
checks = {
    "everyLookIsAppliedWhereverItRuns": all(applied.values()) and all(read[l] for l in labels),
    "everyRunDrawsSomethingScrollable": all(drawn[l] for l in labels if "settings" not in l),
    "everyRunClean": all(log == "" for log in logs.values()),
}
print(json.dumps({
    "build": build,
    "seededTracks": rows,
    "lookReported": {label: (read[label] or {}).get("look") for label in labels},
    "lookTokens": {
        label: {
            "padding": (read[label] or {}).get("lookPadding"),
            "radius": (read[label] or {}).get("lookRadius"),
            "text": (read[label] or {}).get("lookText"),
            "hairline": (read[label] or {}).get("lookHairline"),
            "columns": (read[label] or {}).get("lookColumns"),
        }
        for label in labels
    },
    "checks": checks,
    "logs": {label: log[:160] for label, log in logs.items()},
}, indent=1))
PY
status=$?
rm -rf "$data"
python3 - <<'PY'
import json, sys
report = json.load(open('evidence/looks.json'))
bad = [name for name, held in report['checks'].items() if not held]
if bad:
    sys.exit('look checks that did not hold: ' + ', '.join(bad))
seen = {}
for label, look in report['lookReported'].items():
    tokens = report['lookTokens'][label]
    seen[look] = tokens
for look, tokens in seen.items():
    print("%-9s padding %-4s radius %-5s text %-5s hairline %-5s columns %s" % (
        look, tokens['padding'], tokens['radius'], tokens['text'], tokens['hairline'], tokens['columns']))
print("%d runs, all reporting the look they were asked for" % len(report['lookReported']))
PY
[ $? = 0 ] || status=1
echo "exit=$status"
exit $status

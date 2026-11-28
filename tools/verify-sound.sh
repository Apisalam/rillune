#!/usr/bin/env bash
# The sound card is sixteen sliders and a reset. Each run opens the card and, in one run,
# moves three of them the way the card's own sliders do; the probe reports what the app
# holds. A run that never opens the card is the control, so "it opened" has to be earned.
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
python3 - "$data" 24 <<'PY'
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
        "artist": f"Artist {index % 6}",
        "album": f"Record {index % 3}",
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
connection.execute("INSERT INTO state VALUES('settings', '{\"first_run\": false}')")
connection.commit()
connection.close()
PY

run() {
  local label=$1
  shift
  env RILLUNE_OFFLINE=1 RILLUNE_DATA_DIR="$data" RILLUNE_PAGE=library \
    RILLUNE_STATE="$data/$label.json" RILLUNE_PROBE_FRAME=3 "$@" \
    timeout 25 "$binary" >"$data/$label.log" 2>&1
  printf '%-10s exit=%s log=%s\n' "$label" "$?" "$(wc -c <"$data/$label.log")"
}
run shut
run card env RILLUNE_SOUND=1
run moved env RILLUNE_SOUND=1 "RILLUNE_EFFECTS=speed=1.4;reverb=0.35;eq3=-6"

python3 - "$data" <<'PY' > evidence/sound-card.json
import json, os, sys
data = sys.argv[1]
labels = ["shut", "card", "moved"]
runs, logs = {}, {}
for label in labels:
    path = os.path.join(data, f"{label}.json")
    runs[label] = json.load(open(path)) if os.path.exists(path) else {}
    logs[label] = open(os.path.join(data, f"{label}.log")).read().strip()

def setting(label, key):
    return ((runs[label].get("settings") or {}).get(key))

def near(a, b):
    return isinstance(a, (int, float)) and abs(a - b) < 1e-3

checks = {
    # Not vacuous: the card has to be shut when nothing opens it.
    "theCardIsShutUntilSomethingOpensIt": runs["shut"].get("modal") != "sound",
    "theCardOpensWhenAsked": runs["card"].get("modal") == "sound" and runs["moved"].get("modal") == "sound",
    "theCardHoldsSixteenSliders": runs["card"].get("soundControls") == 16 and runs["moved"].get("soundControls") == 16,
    "theEqualiserHasTenBands": len(setting("card", "eq") or []) == 10,
    "nothingWasTouchedBeforehand": near(setting("card", "speed"), 1.0)
    and near(setting("card", "reverb"), 0.0)
    and near((setting("card", "eq") or [0] * 10)[3], 0.0),
    "theSliderValuesReachTheSettings": near(setting("moved", "speed"), 1.4)
    and near(setting("moved", "reverb"), 0.35)
    and near((setting("moved", "eq") or [0] * 10)[3], -6.0),
    "everyRunReported": all(runs[label] for label in labels),
    "everyRunClean": all(log == "" for log in logs.values()),
}
print(json.dumps({
    "modal": {label: runs[label].get("modal") for label in labels},
    "soundControls": {label: runs[label].get("soundControls") for label in labels},
    "speed": {label: setting(label, "speed") for label in labels},
    "reverb": {label: setting(label, "reverb") for label in labels},
    "eq4": {label: (setting(label, "eq") or [None] * 10)[3] for label in labels},
    "checks": checks,
    "logs": {label: logs[label][:200] for label in labels if logs[label]},
}, indent=1))
PY
status=$?
python3 - <<'PY'
import json, sys
report = json.load(open('evidence/sound-card.json'))
for label in ('shut','card','moved'):
    print("%-6s modal=%-8s sliders=%-3s speed=%-5s band 250Hz=%s" % (
        label, report['modal'][label], report['soundControls'][label],
        report['speed'][label], report['eq4'][label]))
bad = [name for name, held in report['checks'].items() if not held]
if bad:
    sys.exit('sound checks that did not hold: ' + ', '.join(bad))
PY
[ $? = 0 ] || status=1
rm -rf "$data"
echo "exit=$status"
exit $status

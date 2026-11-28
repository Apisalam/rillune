#!/usr/bin/env bash
# Every control on the settings page has to change something. Each run works one control
# through the same handler a click goes to, and the probe reports what the settings ended
# up as. The first run works nothing, which is what makes the rest worth reading: a control
# counts as working only when its value differs from the one the app started with.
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
python3 - "$data" 40 <<'PY'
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
    RILLUNE_STATE="$data/$label.json" RILLUNE_PROBE_FRAME=3 \
    "$@" timeout 30 "$binary" >"$data/$label.log" 2>&1
  printf '%-16s exit=%s log=%s\n' "$label" "$?" "$(wc -c <"$data/$label.log")"
}
run start
run look-detailed env RILLUNE_CHOOSE=theme:Detailed
run look-minimal env RILLUNE_CHOOSE=theme:Minimal
run look-default env RILLUNE_CHOOSE=theme:Rillune
run cache env RILLUNE_CHOOSE=cache:128
run recommend env RILLUNE_CHOOSE=recommendation:Discovery
run palette env RILLUNE_CHOOSE=palette:Expressive
run panel env RILLUNE_CHOOSE=panel:520
run viz env RILLUNE_CHOOSE=vizstyle:Wave
run offline env RILLUNE_TOGGLE=offline:0
run autoplay env RILLUNE_TOGGLE=autoplay:0
run motion env RILLUNE_TOGGLE=motion:1
run sidebar env RILLUNE_TOGGLE=sidebar:0
run tint env RILLUNE_TOGGLE=tint:1
run cookies env RILLUNE_CHOOSE=cookies:Chrome
run source env RILLUNE_CHOOSE=source:SoundCloud
run devices env RILLUNE_TOGGLE=devices:1
run devices-shut env RILLUNE_SETTINGS=1 RILLUNE_TOGGLE=devices:1 RILLUNE_ESCAPE=1

python3 - "$data" <<'PY' > evidence/settings-work.json
import json, os, sys
data = sys.argv[1]
labels = [
    "start", "look-detailed", "look-minimal", "look-default", "cache", "recommend",
    "palette", "panel", "viz", "offline", "autoplay", "motion", "sidebar", "tint",
    "cookies", "source", "devices", "devices-shut",
]
read, logs = {}, {}
for label in labels:
    path = os.path.join(data, f"{label}.json")
    read[label] = json.load(open(path)) if os.path.exists(path) else {}
    logs[label] = open(os.path.join(data, f"{label}.log")).read().strip()

def value(label, key):
    """One setting, or one of the answers the app reports about itself."""
    run = read[label]
    if key.startswith("settings."):
        return (run.get("settings") or {}).get(key.split(".", 1)[1])
    return run.get(key)

# What each control is supposed to end up as. `different` names the starting value it has
# to move away from.
wanted = {
    "look-detailed": (("look",), "settings.theme"),
    "look-minimal": (("look",), "settings.theme"),
    "look-default": (("look",), None),
    "cache": (("settings.cache_mib",), "settings.cache_mib"),
    "recommend": (("recommendation", "settings.recommendation"), "settings.recommendation"),
    "palette": (("settings.palette_style",), "settings.palette_style"),
    "panel": (("settings.right_panel_width",), "settings.right_panel_width"),
    "viz": (("settings.viz_style",), "settings.viz_style"),
    "offline": (("settings.offline",), "settings.offline"),
    "autoplay": (("autoplay", "settings.autoplay"), "settings.autoplay"),
    "motion": (("settings.reduced_motion",), "settings.reduced_motion"),
    "sidebar": (("settings.sidebar_expanded",), "settings.sidebar_expanded"),
    "tint": (("settings.tint_background",), "settings.tint_background"),
    "cookies": (("settings.cookies",), "settings.cookies"),
    "source": (("settings.music_source",), "settings.music_source"),
    "devices": (("devicesOpen",), "devicesOpen"),
}
expected = {
    "look-detailed": "Detailed",
    "look-minimal": "Minimal",
    "look-default": "Rillune",
    "cache": 128,
    "recommend": "Discovery",
    "palette": "Expressive",
    "panel": 520.0,
    "viz": "Wave",
    "offline": False,
    "autoplay": False,
    "motion": True,
    "sidebar": False,
    "tint": True,
    "cookies": "Chrome",
    "source": "SoundCloud",
    "devices": True,
}

def pick(label, keys):
    for key in keys:
        found = value(label, key)
        if found is not None:
            return found
    return None


worked, moved, details = {}, {}, {}
for label, (keys, starting) in wanted.items():
    got = pick(label, keys)
    worked[label] = got == expected.get(label)
    if starting:
        moved[label] = value("start", starting) != got
    details[label] = {"before": value("start", keys[0]), "after": got}

looks = [read[label].get("look") for label in ("start", "look-detailed", "look-minimal")]
checks = {
    "everyControlChangedWhatItSays": all(worked.values()),
    # Not vacuous: what a control changed has to differ from what the app started with.
    "everyControlMovedSomethingAwayFromTheDefault": all(moved.values()),
    "theThreeLooksAreThreeDifferentDrawings": len(set(looks)) == 3 and looks[1] == "Detailed" and looks[2] == "Minimal",
    "theLibraryWasReallyRead": (read["start"].get("rows") or 0) >= 5,
    # The output list opens, and Escape puts it away again without taking the listener out
    # of the page they were reading.
    "theOutputListOpensAndEscapeShutsIt": read["devices"].get("devicesOpen") is True
    and read["devices-shut"].get("devicesOpen") is False
    and read["devices-shut"].get("settingsOpen") is True,
    "everyRunReported": all(read[label] for label in labels),
    "everyRunClean": all(log == "" for log in logs.values()),
}
print(json.dumps({
    "controls": details,
    "looks": looks,
    "worked": worked,
    "moved": moved,
    "checks": checks,
    "logs": {label: logs[label][:200] for label in labels if logs[label]},
}, indent=1))
PY
status=$?
python3 - <<'PY'
import json, sys
report = json.load(open('evidence/settings-work.json'))
for label, detail in report['controls'].items():
    print("%-14s before=%-10s after=%s" % (label, str(detail['before'])[:10], detail['after']))
bad = [name for name, held in report['checks'].items() if not held]
if bad:
    sys.exit('settings checks that did not hold: ' + ', '.join(bad))
PY
[ $? = 0 ] || status=1
rm -rf "$data"
echo "exit=$status"
exit $status

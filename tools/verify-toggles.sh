#!/usr/bin/env bash
# The buttons that open something are the buttons that close it again, and the minimise
# button has to do what it says. Each run asks the app to press one of its own toggles a
# set number of times, or to minimise the window, and the state probe says what the app
# ended up with — so a check that passes because nothing happened is impossible.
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
        "artist": f"Artist {index % 8}",
        "album": f"Record {index % 4}",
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
for index in range(6):
    connection.execute(
        "INSERT INTO playlists VALUES(?,?,?)",
        (index + 1, f"Playlist {index}", "[]"),
    )
# A listener who has used the app before: no welcome modal standing in front of the
# first window, so a check of Escape is a check of Escape.
connection.execute(
    "INSERT INTO state VALUES('settings',?)", (json.dumps({"first_run": False}),)
)
connection.commit()
connection.close()
PY

run() {
  local label=$1
  shift
  env RILLUNE_OFFLINE=1 RILLUNE_DATA_DIR="$data" RILLUNE_PAGE=library RILLUNE_WINDOW=1200x800 \
    RILLUNE_STATE="$data/$label.json" "$@" \
    timeout 25 "$binary" >"$data/$label.log" 2>&1
  printf '%-16s exit=%s log=%s\n' "$label" "$?" "$(wc -c <"$data/$label.log")"
}
run settings-none
run settings-one RILLUNE_TOGGLE_SETTINGS=1
run settings-two RILLUNE_TOGGLE_SETTINGS=2
run lyrics-none
run lyrics-one RILLUNE_TOGGLE_LYRICS=1
run lyrics-two RILLUNE_TOGGLE_LYRICS=2
run normal
run minimized RILLUNE_MINIMIZE=1
run lyrics-escape RILLUNE_ESCAPE=1
run settings-escape RILLUNE_SETTINGS=1 RILLUNE_ESCAPE=1
run settings-kept RILLUNE_SETTINGS=1
run outputs-open env RILLUNE_SETTINGS=1 RILLUNE_TOGGLE=devices:1
run outputs-escape env RILLUNE_SETTINGS=1 RILLUNE_TOGGLE=devices:1 RILLUNE_ESCAPE=1

python3 - "$data" <<'PY' > evidence/toggles.json
import json, os, sys
data = sys.argv[1]
labels = [
    "settings-none", "settings-one", "settings-two",
    "lyrics-none", "lyrics-one", "lyrics-two",
    "normal", "minimized",
    "lyrics-escape", "settings-escape", "settings-kept",
    "outputs-open", "outputs-escape",
]
state, logs = {}, {}
for label in labels:
    path = os.path.join(data, f"{label}.json")
    state[label] = json.load(open(path)) if os.path.exists(path) else {}
    logs[label] = open(os.path.join(data, f"{label}.log")).read().strip()

def flag(label, key):
    return state[label].get(key)

checks = {
    # The settings page: closed at the start, open after one press, closed after two.
    "thePageIsClosedUntilSomethingOpensIt": flag("settings-none", "settingsOpen") is False,
    "onePressOfTheSettingsButtonOpensThePage": flag("settings-one", "settingsOpen") is True,
    "theSameButtonClosesThePageAgain": flag("settings-two", "settingsOpen") is False,
    # The now playing panel: the lyrics button is the way out of the lyrics.
    "theLyricsPanelStartsOpen": flag("lyrics-none", "lyricsShown") is True,
    "onePressOfTheLyricsButtonPutsThemAway": flag("lyrics-one", "lyricsShown") is False,
    "andTheNextPressBringsThemBack": flag("lyrics-two", "lyricsShown") is True,
    # The window: it appears at the size asked for without anyone touching it, and the
    # minimise button reaches the window system. Whether the desktop then hid the window is
    # something a listener sees; whether the app asked for it is measured here, and the run
    # that presses nothing is the control that has to report none.
    "theWindowIsOnScreenAtTheSizeAskedFor": flag("normal", "windowSize") == [1200.0, 800.0],
    "minimiseAsksTheWindowSystem": flag("minimized", "minimiseRequests") == 1
    and flag("normal", "minimiseRequests") == 0,
    # Escape puts away what is in front: the lyrics panel, then the settings page.
    "nothingStandsInTheWayAtTheStart": flag("settings-kept", "modal") == "none"
        and flag("lyrics-escape", "modal") == "none",
    "escapePutsTheLyricsAway": flag("lyrics-escape", "lyricsShown") is False,
    "escapeClosesTheSettingsPage": flag("settings-escape", "settingsOpen") is False,
    "theSettingsPageWasOpenBeforeEscape": flag("settings-kept", "settingsOpen") is True,
    # The audio output list: opened by its button, put away by Escape, and the settings
    # page it came from is still there underneath — which is what "goes back to the menu I
    # was in" means.
    "theOutputListOpens": flag("outputs-open", "devicesOpen") is True,
    "escapeGoesBackToThePageItCameFrom": flag("outputs-escape", "devicesOpen") is False
    and flag("outputs-escape", "settingsOpen") is True,
    "everyRunReported": all(state[label] for label in labels),
    "everyRunClean": all(log == "" for log in logs.values()),
}
print(json.dumps({
    "state": {label: {key: state[label].get(key) for key in
                      ("settingsOpen", "rightPanel", "lyricsShown", "windowActive", "modal", "rows",
               "windowSize", "minimiseRequests", "devicesOpen")}
              for label in labels},
    "checks": checks,
    "logs": {label: logs[label][:200] for label in labels},
}, indent=1))
PY
status=$?
python3 - <<'PY'
import json, sys
report = json.load(open('evidence/toggles.json'))
for label, state in report['state'].items():
    print("%-16s settings=%s panel=%s lyrics=%s size=%s min=%s modal=%s" % (
        label, state.get('settingsOpen'), state.get('rightPanel'),
        state.get('lyricsShown'), state.get('windowSize'),
        state.get('minimiseRequests'), state.get('modal')))
bad = [name for name, held in report['checks'].items() if not held]
if bad:
    sys.exit('toggle checks that did not hold: ' + ', '.join(bad))
PY
[ $? = 0 ] || status=1
rm -rf "$data"
echo "exit=$status"
exit $status

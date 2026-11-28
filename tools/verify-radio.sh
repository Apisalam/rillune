#!/usr/bin/env bash
# The local radio: press play on one song and the library decides what comes next.
# A library is seeded with a deliberate shape — one band with several songs, one shared
# record, one shared word, one hidden song, and a field of unrelated songs — and the app
# is asked both what it would play (radioPlan) and what it did play (queueLength).
# The control run turns autoplay off, and the queue has to stay where it was.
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

seed_library() {
  local dir=$1 autoplay=$2 mode=$3
  mkdir -p "$dir" "$dir/sounds"
  python3 - "$dir" "$autoplay" "$mode" <<'PY'
import json, os, sqlite3, sys

where, autoplay, mode = sys.argv[1], sys.argv[2] == "on", sys.argv[3]
sounds = os.path.join(where, "sounds")
os.makedirs(sounds, exist_ok=True)
connection = sqlite3.connect(os.path.join(where, "library.sqlite"))
connection.executescript(
    """
    CREATE TABLE tracks(id TEXT PRIMARY KEY,title TEXT,artist TEXT,album TEXT,local INTEGER,modified INTEGER,data TEXT);
    CREATE TABLE state(key TEXT PRIMARY KEY,data TEXT);
    CREATE TABLE playlists(id INTEGER PRIMARY KEY,name TEXT UNIQUE,tracks TEXT);
    CREATE TABLE history(id TEXT PRIMARY KEY,played INTEGER,count INTEGER DEFAULT 0,skips INTEGER DEFAULT 0);
    """
)

def song(track_id, title, artist, album, plays=0, blocked=False):
    return {
        "id": track_id,
        "title": title,
        "artist": artist,
        "album": album,
        "source": "Local",
        "location": os.path.join(sounds, f"{track_id}.flac"),
        "duration": 200.0,
        "codec": "FLAC",
        "liked": False,
        "blocked": blocked,
        "plays": plays,
        "skips": 0,
        "modified": 1_700_000_000,
    }

songs = [
    song("radio-seed", "Northern Light", "Kai Fen", "Long Road"),
    song("band-1", "Harbour", "Kai Fen", "Long Road"),
    song("band-2", "Lanterns", "Kai Fen", "Long Road", plays=40),
    song("band-3", "Ferries", "Kai Fen", "Long Road"),
    song("band-hidden", "Quiet Room", "Kai Fen", "Long Road", blocked=True),
    song("other-record", "Sunder", "Second Unit", "Long Road"),
    song("word-1", "Northern Sky", "Someone Else", "Elsewhere"),
]
for index in range(12):
    songs.append(song(f"filler-{index}", f"Winter Coat {index}", f"Distant Shore {index}", f"Frost {index}"))
for track in songs:
    connection.execute(
        "INSERT INTO tracks VALUES(?,?,?,?,?,?,?)",
        (track["id"], track["title"], track["artist"], track["album"], 1, track["modified"], json.dumps(track)),
    )
# One song in the queue: exactly the situation the radio exists for. A queue holds the
# songs themselves, not their names, which is what the player writes and has to read back.
connection.execute(
    "INSERT INTO state VALUES('queue',?)",
    (
        json.dumps(
            {
                "tracks": [songs[0]],
                "current": 0,
                "shuffle": False,
                "repeat": 0,
                "position": 0.0,
            }
        ),
    ),
)
connection.execute(
    "INSERT INTO state VALUES('settings',?)",
    (json.dumps({"autoplay": autoplay, "recommendation": mode}),),
)
connection.commit()
connection.close()
PY
}

run() {
  local label=$1 autoplay=$2 mode=${3:-Balanced}
  seed_library "$data/$label" "$autoplay" "$mode"
  if [ ! -f "$data/$label/sounds/radio-seed.flac" ]; then
    ffmpeg -v error -f lavfi -i anullsrc=r=44100:cl=stereo -t 1 -y "$data/$label/sounds/base.flac" >/dev/null 2>&1
  fi
  for name in radio-seed band-1 band-2 band-3 band-hidden other-record word-1 \
    filler-0 filler-1 filler-2 filler-3 filler-4 filler-5 filler-6 filler-7 \
    filler-8 filler-9 filler-10 filler-11; do
    cp "$data/$label/sounds/base.flac" "$data/$label/sounds/$name.flac" 2>/dev/null
  done
  env RILLUNE_OFFLINE=1 RILLUNE_DATA_DIR="$data/$label" RILLUNE_PAGE=queue RILLUNE_PLAY=1 \
    RILLUNE_PROBE_FRAME=4 RILLUNE_PROBE_SETTLED=1 RILLUNE_STATE="$data/$label.json" \
    timeout 30 "$binary" >"$data/$label.log" 2>&1
  printf '%-12s exit=%s log=%s\n' "$label" "$?" "$(wc -c <"$data/$label.log")"
}
# Every song gets a real, silent, one second file: a player that can hear the song is a
# player whose queue can be asked what it will play next.
run on on Balanced
run off off Balanced
run discovery off Discovery

python3 - "$build" "$data" <<'PY' > evidence/radio.json
import json, os, sys
build, data = sys.argv[1], sys.argv[2]
runs = {}
for label in ("on", "off", "discovery"):
    path = os.path.join(data, f"{label}.json")
    runs[label] = json.load(open(path)) if os.path.exists(path) else {}
    runs[label]["_log"] = open(os.path.join(data, f"{label}.log")).read().strip()

def plan(label):
    return [entry["id"] for entry in runs[label].get("radioPlan", [])]

# What the library implies, by hand: the band's most played song first (playing it a lot
# is a reason to play it again), then the band's other two songs in title order, then the
# song from the same record by someone else, then the song that only shares a word. The
# hidden song of the same band is absent, and so are the twelve unrelated ones.
expected = ["band-2", "band-3", "band-1", "other-record", "word-1"]
checks = {
    "theRadioSuggestsFiveSongs": len(plan("off")) == 5,
    "theSuggestionOrderIsTheOneTheLibraryImplies": plan("off") == expected,
    "theHiddenSongIsNeverOffered": "band-hidden" not in plan("off") + plan("discovery"),
    "theQueueWasActuallyExtended": (runs["on"].get("queueLength") or 0) >= 6,
    "theRadioSaysSo": "Radio added" in runs["on"].get("status", ""),
    "autoplayOffLeavesTheQueueAlone": (runs["off"].get("queueLength") or 0) == 1,
    "discoveryIsADifferentQuestion": plan("on") != plan("discovery"),
    "theAppSaysAutoplayIsOn": runs["on"].get("autoplay") is True,
    "theAppSaysAutoplayIsOff": runs["off"].get("autoplay") is False,
    "everyRunClean": all(runs[label]["_log"] == "" for label in runs),
}
print(json.dumps({
    "build": build,
    "expected": expected,
    "plan": {label: plan(label) for label in runs},
    "queueLength": {label: runs[label].get("queueLength") for label in runs},
    "runs": {label: {key: runs[label].get(key) for key in ("page", "autoplay", "recommendation", "queueLength")} for label in runs},
    "checks": checks,
    "logs": {label: runs[label]["_log"][:200] for label in runs},
}, indent=1))
PY
status=$?
python3 - <<'PY'
import json, sys
report = json.load(open('evidence/radio.json'))
print("plan         :", report['plan']['off'])
print("expected     :", report['expected'])
print("discovery    :", report['plan']['discovery'])
print("queue length :", report['queueLength'])
bad = [name for name, held in report['checks'].items() if not held]
if bad:
    sys.exit('radio checks that did not hold: ' + ', '.join(bad))
PY
[ $? = 0 ] || status=1
rm -rf "$data"
echo "exit=$status"
exit $status

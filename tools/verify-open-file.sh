#!/usr/bin/env bash
# Can a file manager open a song with Rillune? A file manager answers "Open with…" by
# running the program with the file appended, sometimes as a path and sometimes as a
# file:// link. This runs the real binary that way — two songs, one missing file and a
# flag — and reads back what the player settled on through the state probe.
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
mkdir -p "$data/music"

# Two real recordings, one of them with a space in its name so the link form matters.
python3 - "$data/music" <<'PY'
import struct, sys, os
folder = sys.argv[1]
for name in ("First Song.wav", "Second Song.wav"):
    path = os.path.join(folder, name)
    # Long enough that the first one is still playing when the probe reads the
    # queue: a fifth of a second would have finished and moved on.
    rate, frames = 8000, 8000 * 3
    samples = b"".join(
        struct.pack("<h", int(9000 * ((i % 40) - 20) / 20)) for i in range(frames)
    )
    body = (
        b"RIFF"
        + struct.pack("<I", 36 + len(samples))
        + b"WAVEfmt "
        + struct.pack("<IHHIIHH", 16, 1, 1, rate, rate * 2, 2, 16)
        + b"data"
        + struct.pack("<I", len(samples))
        + samples
    )
    open(path, "wb").write(body)
PY

one="$data/music/First Song.wav"
two="$data/music/Second Song.wav"
link="file://${two// /%20}"
env RILLUNE_DATA_DIR="$data" RILLUNE_STATE="$data/state.json" \
  timeout 8 "$binary" "$one" "$link" "/no/such/song.mp3" "--not-a-file" >"$data/log" 2>&1
code=$?

python3 - "$build" "$code" "$data" <<'PY' > evidence/open-file.json
import json, os, sys
build, code, data = sys.argv[1:4]
state_path = os.path.join(data, "state.json")
state = json.load(open(state_path)) if os.path.exists(state_path) else None
log = open(os.path.join(data, "log")).read().strip()
print(json.dumps({
    "build": build,
    "exit": int(code),
    "state": state,
    "openedTwoSongs": bool(state) and state["queued"] == 2,
    "playingTheOneAskedFor": bool(state) and state["current"] == "First Song",
    "sourcesAreLocal": bool(state) and all(source == "Local" for source in state["sources"]),
    "missingFileReported": bool(state) and "could not be opened" in state["status"],
    "cleanStart": log == "" and int(code) == 0,
    "log": log[:200],
}, indent=1))
PY
status=$?
rm -rf "$data"
echo "exit=$status"
python3 -m json.tool evidence/open-file.json | head -30
[ "$status" = 0 ] || exit 1
python3 -c "
import json, sys
report = json.load(open('evidence/open-file.json'))
for key in ('openedTwoSongs', 'playingTheOneAskedFor', 'sourcesAreLocal', 'missingFileReported', 'cleanStart'):
    if not report[key]:
        sys.exit(f'{key} did not hold')
"

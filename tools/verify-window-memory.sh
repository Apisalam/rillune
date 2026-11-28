#!/usr/bin/env bash
# Does Rillune open where it was left? Two runs in a private data directory answer it:
# the first opens at an asked-for size and stays up long enough to remember it, and the
# second — asked for nothing — has to come back at that size. The frame probe settles
# what the second window actually was, rather than trusting a log line.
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
want=${WANT:-1100x700}
mkdir -p evidence
data=$(mktemp -d)

env RILLUNE_DATA_DIR="$data" RILLUNE_WINDOW="$want" timeout 4 "$binary" >"$data/first.log" 2>&1
first=$?
# The remembered rectangle is written once the window has been still for a moment, so
# the first run is given the time rather than probed and cut short.
env RILLUNE_DATA_DIR="$data" RILLUNE_BOUNDS="$data/second.json" timeout 8 "$binary" >"$data/second.log" 2>&1
second=$?

python3 - "$build" "$want" "$first" "$second" "$data" <<'PY' > evidence/window-memory.json
import json, os, sys
build, want, first, second, data = sys.argv[1:6]
want_w, want_h = (float(part) for part in want.split("x"))
probe_path = os.path.join(data, "second.json")
probe = json.load(open(probe_path)) if os.path.exists(probe_path) else None
first_log = open(os.path.join(data, "first.log")).read().strip()
second_log = open(os.path.join(data, "second.log")).read().strip()
print(json.dumps({
    "build": build,
    "askedFor": [want_w, want_h],
    "firstRunExit": int(first),
    "secondRunExit": int(second),
    "secondRunProbe": probe,
    "openedWhereItWasLeft": bool(probe) and abs(probe["width"] - want_w) <= 1.0 and abs(probe["height"] - want_h) <= 1.0,
    "firstRunLog": first_log[:200],
    "secondRunLog": second_log[:200],
}, indent=1))
PY
status=$?
rm -rf "$data"
echo "exit=$status"
python3 -m json.tool evidence/window-memory.json | head -22
[ "$status" = 0 ] || exit 1
python3 -c "
import json, sys
report = json.load(open('evidence/window-memory.json'))
if not report['openedWhereItWasLeft']:
    sys.exit('the second run did not open at the remembered size')
if report['secondRunLog']:
    sys.exit('the remembered launch was not clean: ' + report['secondRunLog'])
"

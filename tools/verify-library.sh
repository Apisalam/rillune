#!/usr/bin/env bash
# What happens to a library that cannot be read. A truncated or corrupt database is
# the worst day a catalogue can have; the player has to keep playing through it, leave
# the wreck exactly where it is, and open a new one beside it. The app is started with
# the frame probe, so the check proves a frame was drawn rather than trusting that a
# process stayed alive.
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
probe=$data/probe.json
printf 'not a database at all, not even close' > "$data/library.sqlite"
before=$(sha256sum "$data/library.sqlite" | cut -d' ' -f1)
env RILLUNE_DATA_DIR="$data" RILLUNE_BOUNDS="$probe" timeout 8 "$binary" >"$data/log" 2>&1
code=$?
after=$(sha256sum "$data/library.sqlite" | cut -d' ' -f1)
python3 - "$build" "$code" "$before" "$after" "$data" "$probe" "$data/log" <<'PY' > evidence/library-recovery.json
import json, os, sys
build, code, before, after, data, probe, log = sys.argv[1:8]
code = int(code)
started = os.path.exists(probe) and open(log).read().strip() == ""
files = sorted(
    name
    for name in os.listdir(data)
    if name.startswith("library") and not name.endswith(("-wal", "-shm", "-journal"))
)
print(json.dumps({
    "build": build,
    "exit": code,
    "startedAndDrewAFrame": started,
    "unreadableFileUntouched": before == after,
    "libraryFiles": files,
    "fellBackToANewLibrary": any("fresh" in name for name in files),
    "probe": json.load(open(probe)) if os.path.exists(probe) else None,
}, indent=1))
PY
status=$?
rm -rf "$data"
echo "exit=$status"
python3 -m json.tool evidence/library-recovery.json | head -22
[ "$status" = 0 ] && python3 -c "
import json, sys
report = json.load(open('evidence/library-recovery.json'))
if not (report['startedAndDrewAFrame'] and report['unreadableFileUntouched'] and report['fellBackToANewLibrary']):
    sys.exit('the wreck was not handled as promised')
"

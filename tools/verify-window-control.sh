#!/usr/bin/env bash
# The window has to be movable and resizable. A client-decorated window on Wayland has no
# title bar and no borders of its own, so the app has to offer both: a strip of its chrome
# to drag the window by, and room at the edges for a resize. Resizing is checked by asking
# the running app to change its own size and reading the window back, including a request
# smaller than the floor, which must be refused rather than left broken.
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

probe() {
  local label=$1 start=$2 asked=$3
  env RILLUNE_OFFLINE=1 RILLUNE_DATA_DIR="$data" RILLUNE_WINDOW="$start" RILLUNE_RESIZE="$asked" \
    RILLUNE_BOUNDS="$data/$label.json" timeout 6 "$binary" >"$data/$label.log" 2>&1
  printf '%-20s %s -> %s exit=%s log=%s\n' "$label" "$start" "$asked" "$?" "$(wc -c <"$data/$label.log")"
}
probe bigger 1000x700 1200x820
probe much-bigger 1000x700 1600x1000
probe under-the-floor 1000x700 700x420
probe back-again 1600x1000 900x600

python3 - "$build" "$data" <<'PY' > evidence/window-control.json
import json, os, sys
build, data = sys.argv[1], sys.argv[2]
cases = ["bigger", "much-bigger", "under-the-floor", "back-again"]
read, logs = {}, {}
for case in cases:
    path = os.path.join(data, f"{case}.json")
    read[case] = json.load(open(path)) if os.path.exists(path) else None
    logs[case] = open(os.path.join(data, f"{case}.log")).read().strip()
def size(case):
    state = read[case] or {}
    return (round(state.get("width", 0)), round(state.get("height", 0)))
checks = {
    "windowGrows": size("bigger") == (1200, 820),
    "windowGrowsMuchMore": size("much-bigger") == (1600, 1000),
    "belowTheFloorIsRefused": size("under-the-floor") == (800, 540),
    "windowShrinksBack": size("back-again") == (900, 600),
    "everyRunClean": all(log == "" for log in logs.values()) and all(read[c] for c in cases),
}
print(json.dumps({
    "build": build,
    "sizes": {case: size(case) for case in cases},
    "checks": checks,
    "logs": {case: log[:160] for case, log in logs.items()},
}, indent=1))
PY
status=$?
rm -rf "$data"
python3 - <<'PY'
import json, sys
report = json.load(open('evidence/window-control.json'))
bad = [name for name, held in report['checks'].items() if not held]
if bad:
    sys.exit('window checks that did not hold: ' + ', '.join(bad))
for case, size in report['sizes'].items():
    print("%-18s %sx%s" % (case, size[0], size[1]))
PY
[ $? = 0 ] || status=1
echo "exit=$status"
exit $status

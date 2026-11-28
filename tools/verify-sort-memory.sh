#!/usr/bin/env bash
# The order a listener left the library in has to be there when they come back. A
# settings row is written the way an earlier session would have left it, the app is
# started with nothing asked of it, and the state probe reports the order the running
# list is actually using.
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
want=${WANT:-Added (newest)}

python3 - "$data" "$want" <<'PY'
import json, os, sqlite3, sys
data, want = sys.argv[1], sys.argv[2]
os.makedirs(data, exist_ok=True)
connection = sqlite3.connect(os.path.join(data, "library.sqlite"))
connection.execute("CREATE TABLE IF NOT EXISTS state(key TEXT PRIMARY KEY,data TEXT)")
settings = {"theme": "Dark", "accent": "#5247D1", "sort": want}
connection.execute("INSERT OR REPLACE INTO state VALUES('settings',?)", (json.dumps(settings),))
connection.commit()
connection.close()
PY

env RILLUNE_DATA_DIR="$data" RILLUNE_STATE="$data/state.json" timeout 8 "$binary" >"$data/log" 2>&1
code=$?
python3 - "$build" "$want" "$code" "$data" <<'PY' > evidence/sort-memory.json
import json, os, sys
build, want, code, data = sys.argv[1:5]
path = os.path.join(data, "state.json")
state = json.load(open(path)) if os.path.exists(path) else None
log = open(os.path.join(data, "log")).read().strip()
print(json.dumps({
    "build": build,
    "writtenByTheLastSession": want,
    "exit": int(code),
    "state": state,
    "listUsesThatOrder": bool(state) and state.get("sort") == want,
    "cleanStart": log == "" and int(code) == 0,
    "log": log[:200],
}, indent=1))
PY
status=$?
rm -rf "$data"
echo "exit=$status"
python3 -m json.tool evidence/sort-memory.json | sed -n '1,14p'
[ "$status" = 0 ] || exit 1
python3 -c "
import json, sys
report = json.load(open('evidence/sort-memory.json'))
if not report['listUsesThatOrder']:
    sys.exit('the running list is not using the remembered order')
if not report['cleanStart']:
    sys.exit('the run was not clean')
"

#!/usr/bin/env bash
# Does the installed app open the way a desktop opens things, with no terminal in
# sight? The app is installed into a temporary data directory, started through
# gtk-launch — the same call a shell makes from a menu entry — and the frame probe
# proves it drew, rather than merely surviving a few seconds.
set -u
here=$(cd "$(dirname "$0")/.." && pwd)
cd "$here" || exit 1
export CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-$HOME/.cache/rillune-target}
export PATH=$HOME/.cargo/bin:$PATH
export XDG_RUNTIME_DIR=${XDG_RUNTIME_DIR:-/run/user/$(id -u)}
export WAYLAND_DISPLAY=${WAYLAND_DISPLAY:-wayland-0}
export WINIT_UNIX_BACKEND=wayland
build=${BUILD:-release}
binary="$CARGO_TARGET_DIR/$build/rillune"
[ -x "$binary" ] || { echo "missing $binary; build it first"; exit 1; }
command -v gtk-launch >/dev/null || { echo "gtk-launch is not installed; the menu entry cannot be exercised here"; exit 1; }
mkdir -p evidence
data=$(mktemp -d)
export XDG_DATA_HOME="$data"
export RILLUNE_BOUNDS="$data/probe.json"

"$binary" --install-desktop >"$data/install.log" 2>&1
installed=$?
entry="$data/applications/rillune.desktop"
validated=1
command -v desktop-file-validate >/dev/null && { desktop-file-validate "$entry" >"$data/validate.log" 2>&1; validated=$?; }
gtk-launch rillune >"$data/launch.log" 2>&1
launched=$?
# The shell reports a menu launch as soon as the app is registered, so the frame
# probe is waited for rather than assumed.
for _ in $(seq 40); do
  [ -f "$data/probe.json" ] && break
  sleep 0.25
done
python3 - "$build" "$installed" "$validated" "$launched" "$entry" "$data" <<'PY' > evidence/desktop-launch.json
import json, os, re, sys
build, installed, validated, launched, entry, data = sys.argv[1:7]
entry_text = open(entry).read() if os.path.exists(entry) else ""
exec_line = next((line for line in entry_text.splitlines() if line.startswith("Exec=")), "")
icons = sorted(
    os.path.relpath(os.path.join(root, name), data)
    for root, _, names in os.walk(os.path.join(data, "icons"))
    for name in names
)
print(json.dumps({
    "build": build,
    "installExit": int(installed),
    "entryValid": int(validated) == 0,
    "launchExit": int(launched),
    "menuName": next((l.split("=", 1)[1] for l in entry_text.splitlines() if l.startswith("Name=")), ""),
    "opensWithoutTerminal": 'Terminal=false' in entry_text,
    "windowClass": next((l.split("=", 1)[1] for l in entry_text.splitlines() if l.startswith("StartupWMClass=")), ""),
    "execLine": exec_line,
    "iconFiles": icons,
    "drewFrames": os.path.exists(os.path.join(data, "probe.json")),
    "probe": json.load(open(os.path.join(data, "probe.json"))) if os.path.exists(os.path.join(data, "probe.json")) else None,
    "launchLog": open(os.path.join(data, "launch.log")).read().strip()[:200],
}, indent=1))
PY
status=$?
rm -rf "$data"
echo "exit=$status"
python3 -m json.tool evidence/desktop-launch.json | head -30
[ "$status" = 0 ] || exit 1
python3 -c "
import json, sys
report = json.load(open('evidence/desktop-launch.json'))
for key in ('entryValid', 'opensWithoutTerminal', 'drewFrames'):
    if not report[key]:
        sys.exit(f'{key} did not hold')
if report['iconFiles'] and len(report['iconFiles']) < 8:
    sys.exit('not every icon size was installed')
"

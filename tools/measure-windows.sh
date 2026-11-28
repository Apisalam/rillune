#!/usr/bin/env bash
# What the window actually ends up being. GPUI fixes a window's minimum when it is
# created, so Rillune creates it at the mini player's floor and holds Riff's working
# floor of 800 × 540 itself. Each run asks for one window and reports what the third
# frame measured, which is after any resize the app has asked for.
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
mkdir -p evidence /tmp/rillune-windows
rows=()
probe() {
  local label="$1"
  shift
  local file=/tmp/rillune-windows/$$.json
  rm -f "$file"
  env "$@" RILLUNE_BOUNDS="$file" timeout 8 "$binary" >/tmp/rillune-windows/log 2>&1
  local code=$?
  local size
  size=$(python3 -c "import json,sys;print(json.load(open('$file'))['width'], json.load(open('$file'))['height'])" 2>/dev/null || echo "0 0")
  rows+=("$label|${size}|$code")
}
probe "plain at 1440x900" RILLUNE_WINDOW=1440x900
probe "mini from 1440x900" RILLUNE_MINI=1 RILLUNE_WINDOW=1440x900
probe "mini with lyrics from 1440x900" RILLUNE_MINI=1 RILLUNE_MINI_LYRICS=1 RILLUNE_WINDOW=1440x900
probe "karaoke at 700x620" RILLUNE_KARAOKE=1 RILLUNE_WINDOW=700x620
probe "created below the floor at 400x300" RILLUNE_WINDOW=400x300
python3 - "$build" "${rows[@]}" <<'PY' >evidence/window-sizes.json
import json, sys
build, *rows = sys.argv[1:]
cases = []
for row in rows:
    label, size, code = row.split("|")
    width, height = (float(part) for part in size.split())
    cases.append({
        "case": label,
        "width": width,
        "height": height,
        "exit": int(code),
    })
print(json.dumps({
    "build": build,
    "measured": "the window the app is holding on its third frame",
    "workingFloor": {"width": 800.0, "height": 540.0},
    "mini": {"width": 380.0, "height": 160.0, "withLyrics": 360.0},
    "cases": cases,
}, indent=1))
PY
echo "exit=$?"
python3 -m json.tool evidence/window-sizes.json | head -40

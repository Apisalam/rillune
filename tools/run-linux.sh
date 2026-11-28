#!/usr/bin/env bash
# Rillune — run the built binary on this machine's Wayland session, optionally
# capturing a screenshot for the design comparison against design/*.png.
# Usage: bash tools/run-linux.sh [debug|release] [--shot after_secs out.png]
set -euo pipefail

here=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
profile="${1:-debug}"
shift || true

export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$HOME/.cache/rillune-target}"
export PATH="$HOME/.cargo/bin:$PATH"

# Attach to the active GNOME Wayland session if we were started without it.
if [ -z "${WAYLAND_DISPLAY:-}" ] && [ -S "/run/user/$(id -u)/wayland-0" ]; then
  export XDG_RUNTIME_DIR="/run/user/$(id -u)"
  export WAYLAND_DISPLAY=wayland-0
fi
export WINIT_UNIX_BACKEND=wayland

bin="$CARGO_TARGET_DIR/$profile/rillune"
[ -x "$bin" ] || { echo "not built yet: $bin  (run tools/build-linux.sh first)"; exit 1; }

if [ "${1:-}" = "--shot" ]; then
  delay="${2:-4}"; out="${3:-evidence/rillune-$profile.png}"
  mkdir -p "$(dirname "$out")"
  export RILLUNE_WINDOW="${RILLUNE_WINDOW:-1600x1000}"
  echo "window: $RILLUNE_WINDOW"
  "$bin" >/tmp/rillune-run.log 2>&1 &
  pid=$!
  sleep "$delay"
  bash "$here/tools/shot-linux.sh" "$out" "$RILLUNE_WINDOW" || true
  kill "$pid" 2>/dev/null || true
  echo "--- log tail ---"; tail -20 /tmp/rillune-run.log
else
  exec "$bin"
fi

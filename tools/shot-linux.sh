#!/usr/bin/env bash
# Rillune — grab one frame of the running desktop for the design comparison
# against design/*.png.
#
# GNOME on Wayland refuses the old shell screenshot API and offers no screencopy
# protocol, so this goes through the desktop portal, which asks once. A headless
# Weston works too: `weston --backend=headless` refuses captures, but
# `weston --backend=wayland` (a nested session) runs Rillune, and its own
# weston-screenshooter can grab it wherever capture is permitted.
#
# Usage: bash tools/shot-linux.sh [out.png] [window WxH]
set -euo pipefail

here=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
out="${1:-$here/evidence/rillune-shot.png}"
window="${2:-1600x1000}"
mkdir -p "$(dirname "$out")"

export XDG_RUNTIME_DIR="${XDG_RUNTIME_DIR:-/run/user/$(id -u)}"

portal_shot() {
  local reply tmp request
  tmp=$(mktemp --directory)
  timeout 25s dbus-monitor --session \
    "interface=org.freedesktop.portal.Request" >"$tmp/events" 2>/dev/null &
  local watcher=$!
  sleep 1
  request=$(gdbus call --session \
    --dest org.freedesktop.portal.Desktop \
    --object-path /org/freedesktop/portal/desktop \
    --method org.freedesktop.portal.Screenshot.Screenshot "" \
    "{ \"interactive\": <false> }" 2>/dev/null |
    sed -n "s/.*'\(\/org\/freedesktop\/portal\/desktop\/request[^']*\)'.*/\1/p")
  echo "click Allow on the screenshot dialog${request:+ ($request)}"
  wait "$watcher" 2>/dev/null || true
  reply=$(sed -n "s/.*uri '\(file:[^']*\)'.*/\1/p" "$tmp/events" | head -1)
  rm -rf "$tmp"
  [ -n "$reply" ] || return 1
  local path=${reply#file://}
  cp "$path" "$out" && echo "screenshot: $out"
}

if command -v weston-screenshooter >/dev/null && [ -n "${WESTON_CAPTURE:-}" ]; then
  weston-screenshooter "$out" && echo "screenshot: $out"
elif portal_shot; then
  :
else
  echo "no frame came back — press Print Screen with Rillune showing and drop the"
  echo "picture into $out, then run tools/compare-linux.sh on it"
  exit 1
fi

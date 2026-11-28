#!/usr/bin/env bash
# Install Rillune for the current user — no root, no terminal needed afterwards.
#
# The binary goes to ~/.local/bin/rillune and the app then registers itself in the
# applications menu with `--install-desktop`, so the menu entry points at a stable
# path instead of at a build directory. Afterwards Rillune is found by the app grid,
# the Activities search and the dock, exactly like any other player.
set -euo pipefail
here=$(cd "$(dirname "$0")/.." && pwd)
cd "$here" || exit 1
export CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-$HOME/.cache/rillune-target}
export PATH=$HOME/.cargo/bin:$PATH
if [ "${SKIP_BUILD:-0}" != 1 ]; then
  echo "building the release binary"
  cargo build --release
fi
binary="$CARGO_TARGET_DIR/release/rillune"
[ -x "$binary" ] || { echo "missing $binary"; exit 1; }
prefix=${PREFIX:-$HOME/.local}
mkdir -p "$prefix/bin"
# Write to a temporary name and move it, so a running copy is never overwritten in
# place, which is what makes a file busy on Linux.
install -m 755 "$binary" "$prefix/bin/rillune.new"
mv -f "$prefix/bin/rillune.new" "$prefix/bin/rillune"
"$prefix/bin/rillune" --install-desktop
echo
echo "Rillune is installed in $prefix"
case ":$PATH:" in
  *":$prefix/bin:"*) ;;
  *) echo "Add $prefix/bin to PATH to start it from a terminal; the menu entry works without it." ;;
esac
echo "Start it from the applications grid, or with: rillune"
echo "To take it back out: tools/uninstall-linux.sh"

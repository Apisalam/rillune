#!/usr/bin/env bash
# Take the user install back out: the menu entry, the icons, and the binary.
set -euo pipefail
prefix=${PREFIX:-$HOME/.local}
if [ -x "$prefix/bin/rillune" ]; then
  "$prefix/bin/rillune" --uninstall-desktop
  rm -f "$prefix/bin/rillune"
  echo "Rillune was removed from $prefix"
else
  # The entry may exist from an install whose binary has already moved.
  rillune --uninstall-desktop 2>/dev/null || echo "nothing installed in $prefix"
fi

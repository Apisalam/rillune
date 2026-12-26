#!/usr/bin/env bash
# One file that runs on any recent Linux desktop: the program with its menu entry and
# icons, in the AppImage format. BINARY names the program to pack. RUNTIME names the small program
# that every AppImage begins with: then mksquashfs makes the file and nothing is fetched.
set -euo pipefail
cd "$(dirname "$0")/.."
binary=${BINARY:-target/dist/rillune}
version=$(sed -n 's/^version = "\([^"]*\)"/\1/p' Cargo.toml | tr -d '\r' | head -1)
machine=$(uname -m)
dir=dist/Rillune.AppDir
rm -rf "$dir"
mkdir -p "$dir/usr/bin" "$dir/usr/share/applications" "$dir/usr/share/icons"
install -m 755 "$binary" "$dir/usr/bin/rillune"
ffmpeg=${FFMPEG:-dist/ffmpeg/ffmpeg}
if [ -x "$ffmpeg" ]; then
  mkdir -p "$dir/usr/lib/rillune"
  install -m 755 "$ffmpeg" "$dir/usr/lib/rillune/ffmpeg"
else
  echo "warning: $ffmpeg is missing, so this AppImage comes without FFmpeg"
fi
sed -e 's/\r$//' -e 's|@EXEC@|rillune|' -e 's|@ICON@|rillune|' packaging/rillune.desktop > "$dir/rillune.desktop"
cp "$dir/rillune.desktop" "$dir/usr/share/applications/rillune.desktop"
cp -r assets/hicolor "$dir/usr/share/icons/hicolor"
cp assets/hicolor/256x256/apps/rillune.png "$dir/rillune.png"
ln -sf rillune.png "$dir/.DirIcon"
cat > "$dir/AppRun" <<'RUN'
#!/bin/sh
here=$(dirname "$(readlink -f "$0")")
exec "$here/usr/bin/rillune" "$@"
RUN
chmod 755 "$dir/AppRun"
out="dist/Rillune-$version-$machine.AppImage"
if [ -n "${RUNTIME:-}" ]; then
  mksquashfs "$dir" "$dir.squashfs" -root-owned -noappend -comp zstd -Xcompression-level 19 -no-progress > /dev/null
  cat "$RUNTIME" "$dir.squashfs" > "$out"
  chmod 755 "$out"
  rm -rf "$dir" "$dir.squashfs"
  echo "wrote $out"
  exit 0
fi
tool=dist/appimagetool
if [ ! -x "$tool" ]; then
  curl -fsSL -o "$tool" "https://github.com/AppImage/appimagetool/releases/download/1.9.0/appimagetool-$machine.AppImage"
  chmod 755 "$tool"
fi
# Unpacked rather than mounted, so the tool also runs where FUSE is missing.
ARCH=$machine APPIMAGE_EXTRACT_AND_RUN=1 "$tool" --no-appstream "$dir" "$out"
rm -rf "$dir" "$tool"
echo "wrote $out"

#!/usr/bin/env bash
# Build a Debian package so Rillune installs the way Spotify does: one file, then it
# is in the applications grid for every user on the machine.
#
# The version comes from Cargo.toml, the architecture from dpkg, and the menu entry
# and icons are the same files the app installs for a single user, so the package
# cannot drift from the program.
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
version=$(sed -n 's/^version = "\([^"]*\)"/\1/p' Cargo.toml | head -1)
architecture=$(dpkg --print-architecture)
stage="$here/dist/stage"
package="$here/dist/rillune_${version}_${architecture}.deb"
rm -rf "$stage"
mkdir -p "$stage/usr/bin" "$stage/usr/share/applications" "$stage/DEBIAN"
# FFmpeg comes along, so that nothing has to be fetched (packaging/ffmpeg-desktop.sh).
ffmpeg=${FFMPEG:-$here/dist/ffmpeg/ffmpeg}
if [ -x "$ffmpeg" ]; then
  mkdir -p "$stage/usr/lib/rillune"
  install -m 755 "$ffmpeg" "$stage/usr/lib/rillune/ffmpeg"
else
  echo "warning: $ffmpeg is missing, so this package comes without FFmpeg"
fi
install -m 755 "$binary" "$stage/usr/bin/rillune"
sed -e "s|@EXEC@|/usr/bin/rillune|" -e "s|@ICON@|rillune|" \
  packaging/rillune.desktop > "$stage/usr/share/applications/rillune.desktop"
chmod 644 "$stage/usr/share/applications/rillune.desktop"
find assets/hicolor -type f | while read -r file; do
  target="$stage/usr/share/icons/${file#assets/}"
  mkdir -p "$(dirname "$target")"
  install -m 644 "$file" "$target"
done
cat > "$stage/DEBIAN/control" <<CONTROL
Package: rillune
Version: $version
Section: sound
Priority: optional
Architecture: $architecture
Maintainer: apisalam <apisalam@rillune.app>
Depends: libasound2t64 | libasound2, libxcb1, libxcb-xkb1, libxkbcommon0,
 libxkbcommon-x11-0, libc6, libgcc-s1
Recommends: pkexec | policykit-1, xdg-utils, xdg-desktop-portal
Description: music player with lyrics, playlists and a sound lab
 Rillune plays a local library, YouTube and SoundCloud recordings, keeps playlists,
 a queue and a history, shows timed lyrics, and shapes the sound with speed, pitch,
 echo, reverb, distortion, crossfade and a ten band equaliser. It draws its own
 interface and needs no web runtime.
CONTROL
mkdir -p "$here/dist"
dpkg-deb --build --root-owner-group "$stage" "$package" >&2
rm -rf "$stage"
echo "wrote $package"
dpkg-deb --info "$package" | sed -n '1,20p'
echo "--- contents"
dpkg-deb --contents "$package" | awk '{print $NF}' | grep -v '/$' | sort
echo "--- menu entry inside the package"
tmp=$(mktemp -d)
dpkg-deb --extract "$package" "$tmp"
desktop-file-validate "$tmp/usr/share/applications/rillune.desktop" && echo "the packaged entry validates"
rm -rf "$tmp"

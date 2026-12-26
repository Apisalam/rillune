#!/usr/bin/env bash
# Build a Debian package so Rillune installs the way Spotify does: one file, then it
# is in the applications grid for every user on the machine.
#
# The version comes from Cargo.toml, the architecture from dpkg, and the menu entry
# and icons are the same files the app installs for a single user, so the package
# cannot drift from the program.
#
#   tools/package-linux.sh                 builds what is shipped, and packs it
#   BINARY=<program> tools/package-linux.sh    packs this one
#   FFMPEG=<program>    the FFmpeg that comes along (packaging/ffmpeg-desktop.sh makes it)
#   OUT=<folder>        where the package goes; dist/ otherwise
set -euo pipefail
here=$(cd "$(dirname "$0")/.." && pwd)
cd "$here"
export CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-$HOME/.cache/rillune-target}
export PATH=$PATH:$HOME/.cargo/bin
binary=${BINARY:-}
if [ -z "$binary" ]; then
  binary="$CARGO_TARGET_DIR/release/rillune"
  if [ "${SKIP_BUILD:-0}" != 1 ]; then
    echo "building the program as it is shipped"
    # Where it was built is in no file: not from Rust, not from the C that comes along.
    crates=${CARGO_HOME:-$HOME/.cargo}
    c="-ffile-prefix-map=$here=. -ffile-prefix-map=$crates=cargo -ffile-prefix-map=$CARGO_TARGET_DIR=target"
    CFLAGS="${CFLAGS:-} $c" CXXFLAGS="${CXXFLAGS:-} $c" \
      RUSTFLAGS="${RUSTFLAGS:-} --remap-path-prefix=$here=. --remap-path-prefix=$crates=cargo --remap-path-prefix=$CARGO_TARGET_DIR=target" \
      cargo build --profile dist --locked
    binary="$CARGO_TARGET_DIR/dist/rillune"
  fi
fi
[ -x "$binary" ] || { echo "missing $binary"; exit 1; }
version=$(sed -n 's/^version = "\([^"]*\)"/\1/p' Cargo.toml | tr -d '\r' | head -1)
architecture=$(dpkg --print-architecture)
out=${OUT:-$here/dist}
mkdir -p "$out"
package="$(cd "$out" && pwd)/rillune_${version}_${architecture}.deb"
# Not in the project's own folder, which may lie where files have no permissions.
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
chmod 755 "$work"
stage=$work/stage
mkdir -p "$stage/DEBIAN"
# FFmpeg comes along, so that nothing has to be fetched (packaging/ffmpeg-desktop.sh).
ffmpeg=${FFMPEG:-$here/dist/ffmpeg/ffmpeg}
if [ -x "$ffmpeg" ]; then
  install -Dm755 "$ffmpeg" "$stage/usr/lib/rillune/ffmpeg"
else
  echo "warning: $ffmpeg is missing, so this package comes without FFmpeg"
fi
install -Dm755 "$binary" "$stage/usr/bin/rillune"
entry=$stage/usr/share/applications/rillune.desktop
mkdir -p "${entry%/*}"
sed -e 's/\r$//' -e "s|@EXEC@|/usr/bin/rillune|" -e "s|@ICON@|rillune|" packaging/rillune.desktop > "$entry"
find assets/hicolor -type f | while read -r file; do
  install -Dm644 "$file" "$stage/usr/share/icons/${file#assets/}"
done
mkdir -p "$stage/usr/share/doc/rillune"
{ sed 's/\r$//' LICENSE; echo; sed 's/\r$//' packaging/third-party.txt; } > "$stage/usr/share/doc/rillune/copyright"
find "$stage" -type d -exec chmod 755 {} +
chmod 644 "$entry" "$stage/usr/share/doc/rillune/copyright"

# What the program is linked against, as this system names it; and what it opens by name when
# it runs, which no tool sees: the libraries of X11 and Wayland.
linked=""
if command -v dpkg-shlibdeps > /dev/null; then
  mkdir -p "$work/debian" && printf 'Source: rillune\n\nPackage: rillune\nArchitecture: any\n' > "$work/debian/control"
  linked=$(cd "$work" && dpkg-shlibdeps -O "$stage/usr/bin/rillune" 2> /dev/null | sed -n 's/^shlibs:Depends=//p')
fi
[ -n "$linked" ] || linked="libasound2t64 | libasound2, libc6, libfontconfig1, libfreetype6, libgcc-s1, libstdc++6, libxkbcommon0, libxkbcommon-x11-0"
{
  cat <<CONTROL
Package: rillune
Version: $version
Section: sound
Priority: optional
Architecture: $architecture
Installed-Size: $(du -sk --apparent-size "$stage/usr" | cut -f1)
Maintainer: apisalam <apisalam@rillune.app>
Homepage: https://github.com/Apisalam/rillune
Depends: $linked, libx11-6, libx11-xcb1, libxcb1, libxcursor1, libxi6
Recommends: pipewire-alsa | libasound2-plugins, libwayland-client0, pkexec | policykit-1, xdg-utils, xdg-desktop-portal
Suggests: mesa-vulkan-drivers
Description: music player with lyrics, playlists and a sound lab
 Rillune plays a local library, YouTube and SoundCloud recordings, keeps playlists,
 a queue and a history, shows timed lyrics, and shapes the sound with speed, pitch,
 echo, reverb, distortion, crossfade and a ten band equaliser. It draws its own
 interface and needs no web runtime.
CONTROL
} > "$stage/DEBIAN/control"
(cd "$stage" && find usr -type f -print0 | sort -z | xargs -0 md5sum > DEBIAN/md5sums)
chmod 644 "$stage/DEBIAN/"*

# Nothing of the computer it was made on may be inside.
for place in "$here/" "${HOME%/}/" "$CARGO_TARGET_DIR/" "${CARGO_HOME:-$HOME/.cargo}/"; do
  if [ ${#place} -gt 4 ] && grep -rqaF -- "$place" "$stage"; then
    echo "warning: $place is written in what is packed; build it with this script, or with --remap-path-prefix"
  fi
done

# xz is what every Debian and Ubuntu since 2012 can open.
dpkg-deb -Zxz --build --root-owner-group "$stage" "$package" >&2
echo "wrote $package"
dpkg-deb --info "$package" | sed -n '1,24p'
echo "--- contents"
dpkg-deb --contents "$package" | awk '{print $1, $NF}' | grep -v '/$'
echo "--- menu entry inside the package"
dpkg-deb --extract "$package" "$work/out"
if command -v desktop-file-validate > /dev/null; then
  desktop-file-validate "$work/out/usr/share/applications/rillune.desktop" && echo "the packaged entry validates"
fi

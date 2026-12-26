#!/usr/bin/env bash
# Puts the finished program into a Flatpak: one file for every Linux that has Flatpak.
#   BINARY=target/dist/rillune tools/package-flatpak.sh      Needs flatpak, and the network once.
set -euo pipefail
cd "$(dirname "$0")/.."
binary=${BINARY:-target/dist/rillune}
ffmpeg=${FFMPEG:-dist/ffmpeg/ffmpeg}
id=io.github.apisalam.Rillune
version=$(sed -n 's/^version = "\([^"]*\)"/\1/p' Cargo.toml | tr -d '\r' | head -1)
runtime=org.freedesktop.Platform branch=25.08
flatpak remote-add --user --if-not-exists flathub https://dl.flathub.org/repo/flathub.flatpakrepo
flatpak install --user -y --noninteractive flathub "$runtime//$branch"
stage=$(mktemp -d)
flatpak build-init "$stage/app" "$id" "$runtime" "$runtime" "$branch"
to=$stage/app/files
install -Dm755 "$binary" "$to/bin/rillune"
[ -x "$ffmpeg" ] && install -Dm755 "$ffmpeg" "$to/lib/rillune/ffmpeg"
mkdir -p "$to/share/applications" "$to/share/metainfo"
sed -e 's/\r$//' -e "s|@EXEC@|rillune|" -e "s|@ICON@|$id|" packaging/rillune.desktop > "$to/share/applications/$id.desktop"
(cd assets && find hicolor -type f) | while read -r file; do
  end=${file##*.}
  install -Dm644 "assets/$file" "$to/share/icons/$(dirname "$file")/$id.$end"
done
cat > "$to/share/metainfo/$id.metainfo.xml" <<META
<?xml version="1.0" encoding="UTF-8"?>
<component type="desktop-application">
  <id>$id</id>
  <name>Rillune</name>
  <summary>All your music in one place</summary>
  <metadata_license>CC0-1.0</metadata_license>
  <project_license>MIT</project_license>
  <description><p>A light music player: YouTube Music, SoundCloud, your own files, your music server and the Internet Archive, with lyrics, mixes made every day and a sound lab.</p></description>
  <launchable type="desktop-id">$id.desktop</launchable>
  <url type="homepage">https://github.com/Apisalam/rillune</url>
  <content_rating type="oars-1.1"/>
  <releases><release version="$version" date="$(date -u +%F)"/></releases>
</component>
META
# The network and the sound; the music folder and the downloads; the tray, the media keys,
# notifications, the screen's lock and Discord. Nothing else of the computer.
flatpak build-finish "$stage/app" --command=rillune \
  --share=network --share=ipc --socket=wayland --socket=fallback-x11 --socket=pulseaudio --device=dri \
  --filesystem=xdg-music --filesystem=xdg-download --filesystem=xdg-run/discord-ipc-0 \
  --own-name='org.mpris.MediaPlayer2.rillune.*' --own-name=org.mpris.MediaPlayer2.rillune \
  --talk-name=org.kde.StatusNotifierWatcher --talk-name=org.freedesktop.Notifications --talk-name=org.freedesktop.ScreenSaver
flatpak build-export --no-update-summary "$stage/repo" "$stage/app" stable
mkdir -p dist
flatpak build-bundle "$stage/repo" "dist/Rillune-$version-$(uname -m).flatpak" "$id" stable --runtime-repo=https://dl.flathub.org/repo/flathub.flatpakrepo
rm -rf "$stage"
ls -l dist/*.flatpak

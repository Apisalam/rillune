#!/usr/bin/env bash
# Rillune.app in a disk image, with the link to Applications people expect beside it.
# There is no Apple developer account behind it, so it is signed for this machine only
# and the first start takes a right click and Open. BINARY names the program to pack.
set -euo pipefail
cd "$(dirname "$0")/.."
binary=${BINARY:-target/dist/rillune}
version=$(sed -n 's/^version = "\([^"]*\)"/\1/p' Cargo.toml | head -1)
picture=assets/mac/rillune.png
stage=dist/dmg
app="$stage/Rillune.app/Contents"
rm -rf "$stage"
mkdir -p "$app/MacOS" "$app/Resources"
install -m 755 "$binary" "$app/MacOS/rillune"
strip -x "$app/MacOS/rillune"
# FFmpeg comes along, so that nothing has to be fetched (packaging/ffmpeg-desktop.sh).
ffmpeg=${FFMPEG:-dist/ffmpeg/ffmpeg}
if [ -x "$ffmpeg" ]; then
  mkdir -p "$app/Helpers"
  install -m 755 "$ffmpeg" "$app/Helpers/ffmpeg"
  codesign --force --sign - "$app/Helpers/ffmpeg"
else
  echo "warning: $ffmpeg is missing, so this app comes without FFmpeg"
fi
set_dir=$(mktemp -d)/rillune.iconset
mkdir -p "$set_dir"
for size in 16 32 128 256 512; do
  sips -z $size $size "$picture" --out "$set_dir/icon_${size}x${size}.png" > /dev/null
  sips -z $((size * 2)) $((size * 2)) "$picture" --out "$set_dir/icon_${size}x${size}@2x.png" > /dev/null
done
# The smallest has a larger mark of its own.
cp assets/hicolor/16x16/apps/rillune.png "$set_dir/icon_16x16.png"
iconutil -c icns "$set_dir" -o "$app/Resources/rillune.icns"
cat > "$app/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleName</key><string>Rillune</string>
<key>CFBundleDisplayName</key><string>Rillune</string>
<key>CFBundleIdentifier</key><string>app.rillune.player</string>
<key>CFBundleExecutable</key><string>rillune</string>
<key>CFBundleIconFile</key><string>rillune</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleShortVersionString</key><string>$version</string>
<key>CFBundleVersion</key><string>$version</string>
<!-- One pool of memory instead of one for every core, and what is freed goes back at once. Measured: 57 MB without, 18 MB with. -->
<key>LSEnvironment</key><dict><key>MallocSpaceEfficient</key><string>1</string></dict>
<key>LSMinimumSystemVersion</key><string>11.0</string>
<key>LSApplicationCategoryType</key><string>public.app-category.music</string>
<key>NSHighResolutionCapable</key><true/>
<!-- A Mac with two graphics chips stays on the one that saves power. -->
<key>NSSupportsAutomaticGraphicsSwitching</key><true/>
<!-- What macOS asks the listener about, in words that say why. -->
<key>NSLocalNetworkUsageDescription</key><string>Rillune looks for your televisions, speakers and music server.</string>
<key>NSBonjourServices</key><array><string>_googlecast._tcp</string></array>
<key>NSDownloadsFolderUsageDescription</key><string>Songs you download are saved there.</string>
<key>NSDesktopFolderUsageDescription</key><string>Rillune plays the music you chose there.</string>
<key>NSDocumentsFolderUsageDescription</key><string>Rillune plays the music you chose there.</string>
<key>NSRemovableVolumesUsageDescription</key><string>Rillune plays the music you chose there.</string>
<key>NSNetworkVolumesUsageDescription</key><string>Rillune plays the music you chose there.</string>
<key>NSAppleMusicUsageDescription</key><string>Rillune plays the music files in your Music folder.</string>
</dict></plist>
PLIST
codesign --force --deep --sign - "$stage/Rillune.app"
ln -s /Applications "$stage/Applications"
out="dist/Rillune-$version.dmg"
rm -f "$out"
# Left to itself hdiutil guesses the room needed, and guesses too little.
size=$(($(du -sm "$stage" | cut -f1) + 60))
hdiutil create -volname Rillune -srcfolder "$stage" -fs HFS+ -size "${size}m" -ov -format UDZO "$out"
rm -rf "$stage"
echo "wrote $out"

#!/usr/bin/env bash
# Builds the iPhone app on a Mac: the player core as a static library, then the app around it.
#
#   tools/build-ios.sh simulator [file to start from]   for the simulator
#   tools/build-ios.sh phone                            an unsigned .ipa, for AltStore and the like
set -euo pipefail
cd "$(dirname "$0")/.."
kind=${1:-phone}
start=${2:-lib/main.dart}
export IPHONEOS_DEPLOYMENT_TARGET=15.0
case $kind in
    simulator) target=aarch64-apple-ios-sim; place=iphonesimulator ;;
    phone) target=aarch64-apple-ios; place=iphoneos ;;
    *) echo "No such kind: $kind"; exit 1 ;;
esac
rustup target add "$target"
cargo rustc --profile dist -p rillune-mobile --lib --target "$target" --locked --crate-type staticlib
mkdir -p "mobile/ios/engine/$place"
cp "${CARGO_TARGET_DIR:-target}/$target/dist/librillune_mobile.a" "mobile/ios/engine/$place/"
ls -l "mobile/ios/engine/$place"
cd mobile
if [ "$kind" = simulator ]; then
    flutter build ios --simulator --debug -t "$start"
else
    flutter build ios --release --no-codesign -t "$start"
    out=build/ios/ipa-unsigned
    rm -rf "$out" && mkdir -p "$out/Payload"
    cp -R build/ios/iphoneos/Runner.app "$out/Payload/"
    version=$(grep -m1 "^version:" pubspec.yaml | sed -E "s/version: ([0-9.]+).*/\1/")
    (cd "$out" && zip -qry "Rillune-$version.ipa" Payload && shasum -a 256 "Rillune-$version.ipa" > "Rillune-$version.ipa.sha256")
    ls -l "$out"
fi

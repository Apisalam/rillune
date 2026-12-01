#!/usr/bin/env bash
# Builds the FFmpeg that comes with Rillune on macOS and Linux: sound only, no network, a
# program of its own. LGPL 2.1; nothing in it is changed.
#
#   packaging/ffmpeg-desktop.sh <file for the result>
#
# On a Mac it runs on both kinds of them. Needs a C compiler, make, curl and gpg.
set -euo pipefail
mkdir -p "$(dirname "$1")"
result=$(cd "$(dirname "$1")" && pwd)/$(basename "$1")
work=$(mktemp -d)
cd "$work"
cores=$(getconf _NPROCESSORS_ONLN)
sum() { if [ "$(uname)" = Darwin ]; then shasum -a 256 -c -; else sha256sum -c; fi; }
get() { curl -fsSL --retry 3 -o "$2" "$1"; }
get https://downloads.sourceforge.net/project/lame/lame/3.100/lame-3.100.tar.gz lame.tar.gz
get https://downloads.xiph.org/releases/opus/opus-1.5.2.tar.gz opus.tar.gz
get https://ffmpeg.org/releases/ffmpeg-9.1.tar.xz ffmpeg.tar.xz
get https://ffmpeg.org/releases/ffmpeg-9.1.tar.xz.asc ffmpeg.tar.xz.asc
get https://ffmpeg.org/ffmpeg-devel.asc ffmpeg.key
sum <<SUMS
ddfe36cab873794038ae2c1210557ad34857a4b6bdc515785d1da9e175b1da1e  lame.tar.gz
65c1d2f78b9f2fb20082c38cbe47c951ad5839345876e46941612ee87f9a7ce1  opus.tar.gz
1a4d394ae63d190a526cd052eb4415c156b5c5e2df37efab41a7de0b8fde2433  ffmpeg.tar.xz
SUMS
# Signed by the project's release key, and by no other, where there is a program that tells.
if command -v gpg > /dev/null; then
  export GNUPGHOME=$work/gpg
  mkdir -m 700 "$GNUPGHOME"
  gpg -q --import ffmpeg.key
  gpg --status-fd 1 --verify ffmpeg.tar.xz.asc ffmpeg.tar.xz 2> /dev/null | grep -q '^\[GNUPG:\] VALIDSIG FCF986EA15E6E293A5644F10B4322F04D67658D8 '
fi
for f in lame.tar.gz opus.tar.gz ffmpeg.tar.xz; do tar xf "$f"; done
# 3.100 is older than the machines it is built for: newer config files know them.
for f in config.sub config.guess; do cp "opus-1.5.2/$f" lame-3.100/; done
# A symbol that a Mac's linker does not find, named in a list nobody reads.
sed -i.old '/lame_init_old/d' lame-3.100/include/libmp3lame.sym

# Says nothing, unless it fails.
quietly() { "$@" > "$work/log" 2>&1 || { grep -nE "error|Error|undefined" "$work/log" | head -20; tail -15 "$work/log"; exit 1; }; }
list() { local kind=$1; shift; printf -- "--enable-$kind=%s " "$@"; }
# build <arch or nothing> <host for configure> <more for FFmpeg...>
build() {
  local arch=$1 host=$2; shift 2
  local at=$work/b-${arch:-here} flags="-O2 -fPIC -ffunction-sections -fdata-sections -ffile-prefix-map=$work=." link=""
  [ -n "$arch" ] && flags="$flags -arch $arch -mmacosx-version-min=11.0" && link="-arch $arch -mmacosx-version-min=11.0"
  mkdir -p "$at"
  # With their times: otherwise make may take a file for older than what it was made from.
  cp -Rp lame-3.100 opus-1.5.2 ffmpeg-9.1 "$at/"
  (cd "$at/lame-3.100" && CFLAGS="$flags" LDFLAGS="$link" ./configure ${host:+--host="$host"} --prefix="$at/p" --disable-shared --enable-static --disable-frontend --disable-decoder > /dev/null && quietly make -j"$cores" install)
  (cd "$at/opus-1.5.2" && CFLAGS="$flags" LDFLAGS="$link" ./configure ${host:+--host="$host"} --prefix="$at/p" --disable-shared --enable-static --disable-doc --disable-extra-programs > /dev/null && quietly make -j"$cores" install)
  cd "$at/ffmpeg-9.1"
  # What PKG_CONFIG_LIBDIR names is all there is: nothing of this machine goes in.
  export PKG_CONFIG_LIBDIR=$at/p/lib/pkgconfig
  # shellcheck disable=SC2046
  ./configure --pkg-config-flags=--static \
    --extra-cflags="$flags -I$at/p/include" --extra-ldflags="-L$at/p/lib $link" "$@" \
    --disable-everything --disable-autodetect --disable-doc --disable-debug --disable-network --disable-avdevice --disable-ffplay --disable-ffprobe \
    --enable-libmp3lame --enable-libopus --enable-pthreads \
    $(list protocol file pipe) \
    $(list demuxer aac ac3 aiff amr amrnb amrwb ape asf au avi caf dsf dts eac3 flac flv matroska mov mp3 mpc mpc8 mpegts ogg pcm_f32le tak truehd tta w64 wav wv) \
    $(list decoder aac aac_latm ac3 adpcm_ima_qt adpcm_ima_wav adpcm_ms alac amrnb amrwb ape dca dsd_lsbf dsd_lsbf_planar dsd_msbf dsd_msbf_planar eac3 flac mp1float mp2float mp3float mpc7 mpc8 opus pcm_alaw pcm_f32be pcm_f32le pcm_f64le pcm_mulaw pcm_s16be pcm_s16le pcm_s24be pcm_s24le pcm_s32be pcm_s32le pcm_s8 pcm_u8 tak truehd tta vorbis wavpack wmalossless wmapro wmav1 wmav2) \
    $(list parser aac aac_latm ac3 dca flac mlp mpegaudio opus tak vorbis) \
    $(list encoder aac alac flac libmp3lame libopus pcm_f32le pcm_s16le pcm_s24le) \
    $(list muxer flac ipod matroska mp3 mp4 null ogg opus pcm_f32le wav) \
    $(list bsf aac_adtstoasc null) \
    $(list filter aformat anull aresample atrim) \
    || { tail -40 ffbuild/config.log; exit 1; }
  quietly make -j"$cores" ffmpeg
  cp ffmpeg "$work/ffmpeg-${arch:-here}"
  cd "$work"
}
if [ "$(uname)" = Darwin ]; then
  build arm64 aarch64-apple-darwin --enable-cross-compile --target-os=darwin --arch=arm64 --cc="clang -arch arm64"
  build x86_64 x86_64-apple-darwin --enable-cross-compile --target-os=darwin --arch=x86_64 --cc="clang -arch x86_64" --disable-x86asm
  lipo -create -output "$result" ffmpeg-arm64 ffmpeg-x86_64
  strip -x "$result"
  codesign --force --sign - "$result"
  lipo -info "$result"
else
  build "" "" --disable-x86asm
  strip -o "$result" ffmpeg-here
  ldd "$result" || true
fi
chmod 755 "$result"
ls -l "$result"
"$result" -hide_banner -version | head -1

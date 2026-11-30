#!/usr/bin/env bash
# Builds the FFmpeg that comes with the phone app: sound only, no network, a program of its
# own that the app starts as it does on a computer. LGPL 2.1; nothing in it is changed.
#
#   packaging/ffmpeg-android.sh <arm64-v8a|x86_64> <folder for the result>
#
# Needs Linux, make, gpg and ANDROID_NDK_HOME.
set -euo pipefail
abi=$1
mkdir -p "$2"
out=$(cd "$2" && pwd)
case $abi in
    arm64-v8a) arch=aarch64; host=aarch64-linux-android; more= ;;
    x86_64) arch=x86_64; host=x86_64-linux-android; more=--disable-x86asm ;;
    *) echo "No such phone: $abi"; exit 1 ;;
esac
bin=$ANDROID_NDK_HOME/toolchains/llvm/prebuilt/linux-x86_64/bin
export CC=$bin/${host}26-clang AR=$bin/llvm-ar RANLIB=$bin/llvm-ranlib STRIP=$bin/llvm-strip NM=$bin/llvm-nm
work=$(mktemp -d)
cd "$work"
export CFLAGS="-O2 -fPIC -ffunction-sections -fdata-sections -ffile-prefix-map=$work=."

get() { curl -fsSL --retry 3 -o "$2" "$1"; }
get https://downloads.sourceforge.net/project/lame/lame/3.100/lame-3.100.tar.gz lame.tar.gz
get https://downloads.xiph.org/releases/opus/opus-1.5.2.tar.gz opus.tar.gz
get https://ffmpeg.org/releases/ffmpeg-9.1.tar.xz ffmpeg.tar.xz
get https://ffmpeg.org/releases/ffmpeg-9.1.tar.xz.asc ffmpeg.tar.xz.asc
get https://ffmpeg.org/ffmpeg-devel.asc ffmpeg.key
sha256sum -c <<SUMS
ddfe36cab873794038ae2c1210557ad34857a4b6bdc515785d1da9e175b1da1e  lame.tar.gz
65c1d2f78b9f2fb20082c38cbe47c951ad5839345876e46941612ee87f9a7ce1  opus.tar.gz
1a4d394ae63d190a526cd052eb4415c156b5c5e2df37efab41a7de0b8fde2433  ffmpeg.tar.xz
SUMS
# Signed by the project's release key, and by no other.
export GNUPGHOME=$work/gpg
mkdir -m 700 "$GNUPGHOME"
gpg -q --import ffmpeg.key
gpg --status-fd 1 --verify ffmpeg.tar.xz.asc ffmpeg.tar.xz 2>/dev/null | grep -q '^\[GNUPG:\] VALIDSIG FCF986EA15E6E293A5644F10B4322F04D67658D8 '
sha256sum ffmpeg.tar.xz
for f in lame.tar.gz opus.tar.gz ffmpeg.tar.xz; do tar xf "$f"; done

# 3.100 is older than the machines it is built for: newer config files know them.
for f in config.sub config.guess; do cp "opus-1.5.2/$f" lame-3.100/; done
(cd lame-3.100 && ./configure --host="$host" --prefix="$work/p" --disable-shared --enable-static --disable-frontend --disable-decoder >/dev/null && make -j"$(nproc)" install >/dev/null)
(cd opus-1.5.2 && ./configure --host="$host" --prefix="$work/p" --disable-shared --enable-static --disable-doc --disable-extra-programs >/dev/null && make -j"$(nproc)" install >/dev/null)

list() { local kind=$1; shift; printf -- "--enable-$kind=%s " "$@"; }
cd ffmpeg-9.1
# What PKG_CONFIG_LIBDIR names is all there is: nothing of this machine goes in.
export PKG_CONFIG_LIBDIR=$work/p/lib/pkgconfig
# shellcheck disable=SC2046
./configure \
    --enable-cross-compile --target-os=android --arch="$arch" --cc="$CC" --ar="$AR" --ranlib="$RANLIB" --nm="$NM" --strip="$STRIP" \
    --pkg-config=pkg-config --pkg-config-flags=--static \
    --extra-cflags="$CFLAGS -I$work/p/include" --extra-ldflags="-L$work/p/lib -Wl,--gc-sections -Wl,-z,max-page-size=16384" \
    --disable-everything --disable-autodetect --disable-doc --disable-debug --disable-network --disable-avdevice --disable-ffplay --disable-ffprobe \
    --enable-libmp3lame --enable-libopus --enable-pthreads $more \
    $(list protocol file pipe) \
    $(list demuxer aac ac3 aiff amr amrnb amrwb ape asf au avi caf dsf dts eac3 flac flv matroska mov mp3 mpc mpc8 mpegts ogg pcm_f32le tak truehd tta w64 wav wv) \
    $(list decoder aac aac_latm ac3 adpcm_ima_qt adpcm_ima_wav adpcm_ms alac amrnb amrwb ape dca dsd_lsbf dsd_lsbf_planar dsd_msbf dsd_msbf_planar eac3 flac mp1float mp2float mp3float mpc7 mpc8 opus pcm_alaw pcm_f32be pcm_f32le pcm_f64le pcm_mulaw pcm_s16be pcm_s16le pcm_s24be pcm_s24le pcm_s32be pcm_s32le pcm_s8 pcm_u8 tak truehd tta vorbis wavpack wmalossless wmapro wmav1 wmav2) \
    $(list parser aac aac_latm ac3 dca flac mlp mpegaudio opus tak vorbis) \
    $(list encoder aac alac flac libmp3lame libopus pcm_f32le pcm_s16le pcm_s24le) \
    $(list muxer flac ipod matroska mp3 mp4 null ogg opus pcm_f32le wav) \
    $(list bsf aac_adtstoasc null) \
    $(list filter aformat anull aresample atrim) \
    || { tail -40 ffbuild/config.log; exit 1; }
make -j"$(nproc)" ffmpeg >/dev/null
"$STRIP" -o "$out/libffmpeg.so" ffmpeg
cp COPYING.LGPLv2.1 "$out/"
ls -l "$out"
"$bin/llvm-readelf" -lW "$out/libffmpeg.so" | grep -E 'LOAD|NEEDED'
sha256sum "$out/libffmpeg.so"

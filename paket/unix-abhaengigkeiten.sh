#!/usr/bin/env bash
# Builds the static libraries SynqX needs on macOS / Linux, once, into $SYNQX_DEPS (default: ~/synqx-deps):
#   - FFmpeg (LGPL-2.1, no GPL parts): video decoders H.264/H.265 + audio AAC/ALAC + swscale;
#     macOS additionally with VideoToolbox (hardware decoding)
#   - libplist (LGPL-2.1), needed by the AirPlay protocol core (UxPlay)
#   - OpenSSL libcrypto (Apache-2.0), macOS only (Linux uses the static libcrypto.a of the build system)
# Everything is linked statically, so the finished app needs no extra libraries on the target computer.
#
# Baut einmalig die statischen Bibliotheken für macOS/Linux nach $SYNQX_DEPS (Standard ~/synqx-deps).
# Alles wird fest eingebaut: Auf dem Zielrechner muss nichts zusätzlich installiert sein.
set -euo pipefail

FFMPEG_VER=n7.1.1
PLIST_VER=2.6.0
OPENSSL_VER=3.0.16
# Build id: change it when the options below change (forces a rebuild)
BUILD="ffmpeg-$FFMPEG_VER+plist-$PLIST_VER+ssl-$OPENSSL_VER-1"

deps="${SYNQX_DEPS:-$HOME/synqx-deps}"
if [ -f "$deps/version.txt" ] && [ "$(cat "$deps/version.txt")" = "$BUILD" ]; then
  echo "Dependencies up to date: $deps"
  exit 0
fi

os=$(uname -s)
jobs=$( (command -v nproc >/dev/null && nproc) || sysctl -n hw.ncpu)
if [ "$os" = Darwin ]; then
  # also runs on older macOS versions than the build machine
  export MACOSX_DEPLOYMENT_TARGET="${MACOSX_DEPLOYMENT_TARGET:-12.0}"
fi

src=$(mktemp -d)
trap 'rm -rf "$src"' EXIT
rm -rf "$deps"
mkdir -p "$deps"

echo "== FFmpeg $FFMPEG_VER =="
git -c advice.detachedHead=false clone -q --depth 1 --branch "$FFMPEG_VER" https://github.com/FFmpeg/FFmpeg.git "$src/ffmpeg"
extra=()
if [ "$os" = Darwin ]; then
  extra+=(--enable-videotoolbox --enable-hwaccel=h264_videotoolbox,hevc_videotoolbox)
fi
(
  cd "$src/ffmpeg"
  ./configure --prefix="$deps" \
    --disable-everything --disable-programs --disable-doc --disable-network \
    --disable-avdevice --disable-avformat --disable-swresample --disable-postproc --disable-avfilter \
    --disable-debug --disable-autodetect --disable-iconv \
    --enable-pthreads --enable-swscale --enable-pic \
    --enable-decoder=aac,alac,h264,hevc \
    "${extra[@]}" \
    --enable-static --disable-shared >/dev/null
  make -j"$jobs" >/dev/null
  make install >/dev/null
)

echo "== libplist $PLIST_VER =="
curl -fsSL -o "$src/plist.tar.bz2" "https://github.com/libimobiledevice/libplist/releases/download/$PLIST_VER/libplist-$PLIST_VER.tar.bz2"
tar -xjf "$src/plist.tar.bz2" -C "$src"
(
  cd "$src/libplist-$PLIST_VER"
  ./configure --prefix="$deps" --enable-static --disable-shared --without-cython --without-tests --with-pic >/dev/null
  make -j"$jobs" >/dev/null
  make install >/dev/null
)

if [ "$os" = Darwin ]; then
  echo "== OpenSSL $OPENSSL_VER (libcrypto) =="
  curl -fsSL -o "$src/ssl.tar.gz" "https://github.com/openssl/openssl/releases/download/openssl-$OPENSSL_VER/openssl-$OPENSSL_VER.tar.gz"
  tar -xzf "$src/ssl.tar.gz" -C "$src"
  case "$(uname -m)" in
    arm64) target=darwin64-arm64-cc ;;
    *) target=darwin64-x86_64-cc ;;
  esac
  (
    cd "$src/openssl-$OPENSSL_VER"
    ./Configure "$target" --prefix="$deps" --libdir=lib no-shared no-tests no-docs no-apps no-engine no-module >/dev/null
    make -j"$jobs" build_libs >/dev/null
    make install_dev >/dev/null
  )
fi

echo "$BUILD" > "$deps/version.txt"
echo "Dependencies ready: $deps"

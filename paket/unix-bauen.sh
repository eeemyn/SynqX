#!/usr/bin/env bash
# Builds the finished SynqX download for macOS or Linux (whichever system it runs on):
#   macOS: paket/Ausgabe/SynqX-<version>-macos.zip               (SynqX.app, Apple Silicon)
#   Linux: paket/Ausgabe/SynqX-<version>-linux-x86_64.AppImage
# Used by the GitHub workflow; also works by hand on a Mac / Linux PC.
# Needs: Rust, git, cmake, ninja, pkg-config, curl; Linux additionally the packages listed in
# .github/workflows/build.yml (libssl-dev, libasound2-dev, nasm, ...); macOS: Xcode command line tools,
# `brew install cmake ninja pkg-config autoconf automake libtool`.
#
# Baut den fertigen Download für macOS bzw. Linux. Wird vom GitHub-Workflow benutzt.
set -euo pipefail
cd "$(dirname "$0")/.."
root=$PWD
os=$(uname -s)
version=$(grep -m1 '^version' Cargo.toml | cut -d'"' -f2)
deps="${SYNQX_DEPS:-$HOME/synqx-deps}"
uxplay="${UXPLAY_DIR:-$HOME/UxPlay}"
out="$root/paket/Ausgabe"
dist="$root/paket/dist-unix"
jobs=$( (command -v nproc >/dev/null && nproc) || sysctl -n hw.ncpu)
if [ "$os" = Darwin ]; then
  export MACOSX_DEPLOYMENT_TARGET="${MACOSX_DEPLOYMENT_TARGET:-12.0}"
fi
echo "SynqX $version for $os"

echo
echo "[1/6] Static libraries (FFmpeg, libplist, OpenSSL) ..."
SYNQX_DEPS="$deps" bash paket/unix-abhaengigkeiten.sh

echo
echo "[2/6] AirPlay service (airplay-bridge) ..."
commit=$(tr -d '[:space:]' < bridge/uxplay-commit.txt)
if [ ! -d "$uxplay/.git" ]; then
  git clone -q https://github.com/FDH2/UxPlay "$uxplay"
fi
git -C "$uxplay" -c advice.detachedHead=false checkout -q "$commit" 2>/dev/null || {
  git -C "$uxplay" fetch -q origin
  git -C "$uxplay" -c advice.detachedHead=false checkout -q "$commit"
}
ssl=(-DOPENSSL_USE_STATIC_LIBS=TRUE)
[ "$os" = Darwin ] && ssl+=(-DOPENSSL_ROOT_DIR="$deps")
rm -rf bridge/build-unix
PKG_CONFIG_PATH="$deps/lib/pkgconfig" cmake -S bridge -B bridge/build-unix -G Ninja \
  -DCMAKE_BUILD_TYPE=Release -DCMAKE_PREFIX_PATH="$deps" \
  -DUXPLAY_DIR="$uxplay" -DFFMPEG_MINI="$deps" "${ssl[@]}" >/dev/null
ninja -C bridge/build-unix -j "$jobs" >/dev/null
bridge=bridge/build-unix/airplay-bridge
# Must not need any libraries apart from the operating system
if [ "$os" = Darwin ]; then
  if otool -L "$bridge" | tail -n +2 | grep -v -e /usr/lib/ -e /System/Library/; then
    echo "ERROR: airplay-bridge links non-system libraries (see above)"; exit 1
  fi
else
  if ldd "$bridge" | grep -v -e linux-vdso -e ld-linux -e 'lib\(c\|m\|dl\|pthread\|rt\|gcc_s\|resolv\)\.so'; then
    echo "ERROR: airplay-bridge links non-system libraries (see above)"; exit 1
  fi
fi

echo
echo "[3/6] App (Release) ..."
SYNQX_FFMPEG="$deps" cargo build --release -p synqx-desktop
app=target/release/synqx

echo
echo "[4/6] Android tools (adb + scrcpy server) ..."
SCRCPY_VER=5.0.1
SCRCPY_SHA=764eb6f79811d5211fe9df341120882ba9994c7a61b897d7bf3fb662e53bc536
adir="$root/android-unix"
mkdir -p "$adir"
# SYNQX_SKIP_ANDROID=1: package without Android support (only for local tests)
if [ "${SYNQX_SKIP_ANDROID:-}" = 1 ]; then
  echo "skipped"; touch "$adir/adb" "$adir/scrcpy-server"
elif [ ! -x "$adir/adb" ]; then
  plat=$([ "$os" = Darwin ] && echo darwin || echo linux)
  tmp=$(mktemp -d)
  curl -fsSL -o "$tmp/pt.zip" "https://dl.google.com/android/repository/platform-tools-latest-$plat.zip"
  unzip -q "$tmp/pt.zip" -d "$tmp"
  cp "$tmp/platform-tools/adb" "$adir/"
  cp "$tmp/platform-tools/NOTICE.txt" "$adir/NOTICE-platform-tools.txt"
  rm -rf "$tmp"
fi
if [ "${SYNQX_SKIP_ANDROID:-}" != 1 ] && { [ "$(cat "$adir/scrcpy-version.txt" 2>/dev/null)" != "$SCRCPY_VER" ] || [ ! -s "$adir/scrcpy-server" ]; }; then
  curl -fsSL -o "$adir/scrcpy-server.neu" "https://github.com/Genymobile/scrcpy/releases/download/v$SCRCPY_VER/scrcpy-server-v$SCRCPY_VER"
  sum=$( (command -v sha256sum >/dev/null && sha256sum "$adir/scrcpy-server.neu") || shasum -a 256 "$adir/scrcpy-server.neu")
  if [ "${sum%% *}" != "$SCRCPY_SHA" ]; then
    rm -f "$adir/scrcpy-server.neu"; echo "ERROR: scrcpy-server checksum does not match"; exit 1
  fi
  mv "$adir/scrcpy-server.neu" "$adir/scrcpy-server"
  echo "$SCRCPY_VER" > "$adir/scrcpy-version.txt"
  curl -fsSL -o "$adir/LICENSE-scrcpy.txt" "https://raw.githubusercontent.com/Genymobile/scrcpy/v$SCRCPY_VER/LICENSE"
fi

echo
echo "[5/6] Licenses and source code (GPL) ..."
rm -rf "$dist"
mkdir -p "$dist/licenses" "$out"
cp "$uxplay/LICENSE" "$dist/licenses/LICENSE-UxPlay-GPL3.txt"
cp paket/LIESMICH.txt "$dist/licenses/" 2>/dev/null || true
git archive --format=zip -o "$dist/licenses/Quellcode-SynqX.zip" HEAD
git -C "$uxplay" archive --format=zip -o "$dist/licenses/Quellcode-UxPlay.zip" HEAD
{
  echo "SynqX $version"
  echo "airplay-bridge uses UxPlay (GPL-3.0, source included), FFmpeg $(cat "$deps/version.txt") (LGPL-2.1),"
  echo "libplist (LGPL-2.1) and OpenSSL (Apache-2.0). Android: adb (Apache-2.0), scrcpy-server (Apache-2.0)."
} > "$dist/licenses/THIRD-PARTY.txt"

echo
echo "[6/6] Package ..."
if [ "$os" = Darwin ]; then
  bundle="$dist/SynqX.app"
  mkdir -p "$bundle/Contents/MacOS/android" "$bundle/Contents/Resources"
  cp "$app" "$bundle/Contents/MacOS/SynqX"
  cp "$bridge" "$bundle/Contents/MacOS/airplay-bridge"
  cp "$adir/adb" "$adir/scrcpy-server" "$bundle/Contents/MacOS/android/"
  cp -R "$dist/licenses" "$bundle/Contents/Resources/"
  # App icon (.icns) from the 256 px PNG
  iconset="$dist/SynqX.iconset"
  mkdir -p "$iconset"
  for s in 16 32 128 256; do
    sips -z $s $s crates/desktop/res/icon-256.png --out "$iconset/icon_${s}x${s}.png" >/dev/null
    d=$((s * 2)); [ $d -le 256 ] && sips -z $d $d crates/desktop/res/icon-256.png --out "$iconset/icon_${s}x${s}@2x.png" >/dev/null
  done
  iconutil -c icns "$iconset" -o "$bundle/Contents/Resources/SynqX.icns"
  rm -rf "$iconset"
  sed -e "s/@VERSION@/$version/g" -e "s/@MINOS@/$MACOSX_DEPLOYMENT_TARGET/g" paket/macos/Info.plist > "$bundle/Contents/Info.plist"
  # No paid Apple developer account: "ad-hoc" signature only (required on Apple Silicon).
  # Gatekeeper therefore asks once on first start (see README).
  codesign --force --deep --sign - "$bundle"
  codesign --verify --deep --strict "$bundle"
  zip="$out/SynqX-$version-macos.zip"
  rm -f "$zip"
  ditto -c -k --keepParent "$bundle" "$zip"
  file="$zip"
else
  appdir="$dist/SynqX.AppDir"
  mkdir -p "$appdir/usr/bin/android" "$appdir/usr/share/licenses/synqx"
  cp "$app" "$appdir/usr/bin/synqx"
  cp "$bridge" "$appdir/usr/bin/airplay-bridge"
  cp "$adir/adb" "$adir/scrcpy-server" "$appdir/usr/bin/android/"
  cp -R "$dist/licenses/." "$appdir/usr/share/licenses/synqx/"
  cp paket/linux/synqx.desktop "$appdir/synqx.desktop"
  cp crates/desktop/res/icon-256.png "$appdir/synqx.png"
  cp paket/linux/AppRun "$appdir/AppRun"
  chmod 755 "$appdir/AppRun" "$appdir/usr/bin/"* "$appdir/usr/bin/android/adb"
  tool="$HOME/.cache/synqx/appimagetool-x86_64.AppImage"
  if [ ! -x "$tool" ]; then
    mkdir -p "$(dirname "$tool")"
    curl -fsSL -o "$tool" https://github.com/AppImage/appimagetool/releases/download/continuous/appimagetool-x86_64.AppImage
    chmod 755 "$tool"
  fi
  file="$out/SynqX-$version-linux-x86_64.AppImage"
  rm -f "$file"
  # without FUSE (CI): let the tool unpack itself
  ARCH=x86_64 APPIMAGE_EXTRACT_AND_RUN=1 "$tool" --no-appstream "$appdir" "$file" >/dev/null
fi

( cd "$out" && { command -v sha256sum >/dev/null && sha256sum "$(basename "$file")" || shasum -a 256 "$(basename "$file")"; } > "$(basename "$file").sha256" )
echo
echo "DONE: $file ($(du -h "$file" | cut -f1))"
cat "$file.sha256"

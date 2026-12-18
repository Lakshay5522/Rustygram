#!/usr/bin/env bash
#
# Puts libtdjson.so into app/src/main/jniLibs/<abi>/ for every ABI.
#
# There is no official prebuilt TDLib for Android, so you have two options:
#
#   1. You already have libtdjson.so for each ABI (from a build you made, or a
#      maintained prebuilt you trust). Point TDJSON_DIR at a folder laid out as
#      <dir>/<abi>/libtdjson.so and this script copies them in:
#
#        TDJSON_DIR=/path/to/prebuilt scripts/fetch-tdlib.sh
#
#   2. Build it from source. Clone https://github.com/tdlib/td, then:
#
#        TD_SRC=/path/to/td scripts/fetch-tdlib.sh
#
#      A full build is slow (tens of minutes per ABI) and needs several GB of
#      disk; it also needs cmake and ninja on PATH.
#
# Nothing here downloads binaries from an unverified source.

set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
OUT_BASE="$ROOT/app/src/main/jniLibs"
ABIS="${ABIS:-arm64-v8a,armeabi-v7a}"
API=26

NDK="${ANDROID_NDK_HOME:-${ANDROID_NDK_ROOT:-}}"
if [ -z "$NDK" ] && [ -n "${ANDROID_HOME:-}" ] && [ -d "$ANDROID_HOME/ndk" ]; then
  NDK="$(ls -d "$ANDROID_HOME"/ndk/* 2>/dev/null | sort -V | tail -n1)"
fi

IFS=',' read -r -a ABI_ARRAY <<< "$ABIS"

copy_prebuilt() {
  local dir="$1"
  local found=0
  for ABI in "${ABI_ARRAY[@]}"; do
    local src="$dir/$ABI/libtdjson.so"
    if [ -f "$src" ]; then
      mkdir -p "$OUT_BASE/$ABI"
      cp -f "$src" "$OUT_BASE/$ABI/libtdjson.so"
      echo "==> copied $src"
      found=1
    else
      echo "WARN: $src not found" >&2
    fi
  done
  [ "$found" -eq 1 ]
}

build_from_source() {
  local src="$1"
  if ! command -v cmake >/dev/null 2>&1; then
    echo "ERROR: cmake not found on PATH" >&2
    return 1
  fi
  if [ -z "$NDK" ] || [ ! -d "$NDK" ]; then
    echo "ERROR: Android NDK not found (set ANDROID_NDK_HOME)" >&2
    return 1
  fi

  for ABI in "${ABI_ARRAY[@]}"; do
    local build_dir="$ROOT/rust/tdlib-build/$ABI"
    echo "==> configuring TDLib for $ABI"
    cmake -S "$src" -B "$build_dir" \
      -DCMAKE_TOOLCHAIN_FILE="$NDK/build/cmake/android.toolchain.cmake" \
      -DANDROID_ABI="$ABI" \
      -DANDROID_PLATFORM="android-$API" \
      -DCMAKE_BUILD_TYPE=Release \
      -DTD_ENABLE_LTO=OFF \
      -DTD_ENABLE_JNI=OFF \
      -DTD_ENABLE_DOTNET=OFF \
      -DTD_ENABLE_EXAMPLES=OFF \
      -DTD_ENABLE_TESTS=OFF
    echo "==> building tdjson for $ABI (this takes a while)"
    cmake --build "$build_dir" --target tdjson -j "$(getconf _NPROCESSORS_ONLN || echo 4)"

    local so
    so="$(find "$build_dir" -name 'libtdjson.so' -type f | head -n1)"
    if [ -z "$so" ]; then
      echo "ERROR: libtdjson.so not produced for $ABI" >&2
      return 1
    fi
    mkdir -p "$OUT_BASE/$ABI"
    cp -f "$so" "$OUT_BASE/$ABI/libtdjson.so"
    echo "==> $OUT_BASE/$ABI/libtdjson.so"
  done
}

if [ -n "${TDJSON_DIR:-}" ]; then
  copy_prebuilt "$TDJSON_DIR" || { echo "ERROR: no libtdjson.so found under $TDJSON_DIR" >&2; exit 1; }
elif [ -n "${TD_SRC:-}" ]; then
  build_from_source "$TD_SRC"
else
  cat >&2 <<'EOF'
ERROR: nothing to do.

Set one of:
  TDJSON_DIR=/path/to/prebuilt   # <dir>/<abi>/libtdjson.so
  TD_SRC=/path/to/td             # a checkout of https://github.com/tdlib/td

Example:
  git clone --depth 1 https://github.com/tdlib/td ~/td
  TD_SRC=~/td scripts/fetch-tdlib.sh
EOF
  exit 1
fi

echo "==> libtdjson.so ready for: $ABIS"

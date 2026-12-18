#!/usr/bin/env bash
#
# Builds librustgram_core.so for the requested Android ABIs and copies it into
# app/src/main/jniLibs/<abi>/ so Gradle packages it.
#
# Usage: scripts/build-rust.sh [debug|release] [abi1,abi2,...]
#
# Requires: cargo + rustup, and an Android NDK (ANDROID_NDK_HOME, or a
# $ANDROID_HOME/ndk/* install). Fails loudly rather than producing an APK
# without the core inside it.

set -euo pipefail

PROFILE="${1:-debug}"
ABIS="${2:-arm64-v8a,armeabi-v7a}"

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
MANIFEST="$ROOT/rust/Cargo.toml"
OUT_BASE="$ROOT/app/src/main/jniLibs"
API=26

if ! command -v cargo >/dev/null 2>&1; then
  echo "ERROR: cargo not found. Install Rust from https://rustup.rs and re-run." >&2
  exit 1
fi

NDK="${ANDROID_NDK_HOME:-${ANDROID_NDK_ROOT:-}}"
if [ -z "$NDK" ] && [ -n "${ANDROID_HOME:-}" ] && [ -d "$ANDROID_HOME/ndk" ]; then
  NDK="$(ls -d "$ANDROID_HOME"/ndk/* 2>/dev/null | sort -V | tail -n1)"
fi
if [ -z "$NDK" ] || [ ! -d "$NDK" ]; then
  echo "ERROR: Android NDK not found." >&2
  echo "       Set ANDROID_NDK_HOME, e.g. export ANDROID_NDK_HOME=\$ANDROID_HOME/ndk/26.1.10909125" >&2
  exit 1
fi

case "$(uname -s)" in
  Darwin) HOST_TAG="darwin-x86_64" ;;
  *)      HOST_TAG="linux-x86_64" ;;
esac
TOOLCHAIN="$NDK/toolchains/llvm/prebuilt/$HOST_TAG"
if [ ! -d "$TOOLCHAIN" ]; then
  echo "ERROR: NDK toolchain not found at $TOOLCHAIN" >&2
  exit 1
fi

CARGO_FLAGS=()
if [ "$PROFILE" = "release" ]; then
  CARGO_FLAGS+=(--release)
fi

target_for_abi() {
  case "$1" in
    arm64-v8a)   echo "aarch64-linux-android" ;;
    armeabi-v7a) echo "armv7-linux-androideabi" ;;
    x86_64)      echo "x86_64-linux-android" ;;
    x86)         echo "i686-linux-android" ;;
    *)           echo "" ;;
  esac
}

clang_for_abi() {
  case "$1" in
    arm64-v8a)   echo "aarch64-linux-android${API}-clang" ;;
    armeabi-v7a) echo "armv7a-linux-androideabi${API}-clang" ;;
    x86_64)      echo "x86_64-linux-android${API}-clang" ;;
    x86)         echo "i686-linux-android${API}-clang" ;;
    *)           echo "" ;;
  esac
}

IFS=',' read -r -a ABI_ARRAY <<< "$ABIS"
MISSING_TDJSON=()

for ABI in "${ABI_ARRAY[@]}"; do
  TRIPLE="$(target_for_abi "$ABI")"
  CLANG="$(clang_for_abi "$ABI")"
  if [ -z "$TRIPLE" ]; then
    echo "WARN: unknown ABI '$ABI', skipping" >&2
    continue
  fi

  if ! rustup target list --installed | grep -qx "$TRIPLE"; then
    echo "==> adding Rust target $TRIPLE"
    rustup target add "$TRIPLE"
  fi

  echo "==> building $ABI ($TRIPLE, $PROFILE)"
  ENV_TRIPLE="$(echo "$TRIPLE" | tr 'a-z-' 'A-Z_')"
  env \
    "CARGO_TARGET_${ENV_TRIPLE}_LINKER=$TOOLCHAIN/bin/$CLANG" \
    "CC_$TRIPLE=$TOOLCHAIN/bin/$CLANG" \
    "CXX_$TRIPLE=$TOOLCHAIN/bin/${CLANG}++" \
    "AR_$TRIPLE=$TOOLCHAIN/bin/llvm-ar" \
    "RANLIB_$TRIPLE=$TOOLCHAIN/bin/llvm-ranlib" \
    cargo build --manifest-path "$MANIFEST" --target "$TRIPLE" \
      ${CARGO_FLAGS[@]+"${CARGO_FLAGS[@]}"}

  SRC="$ROOT/rust/target/$TRIPLE/$PROFILE/librustgram_core.so"
  if [ ! -f "$SRC" ]; then
    echo "ERROR: expected $SRC to exist after the build" >&2
    exit 1
  fi
  mkdir -p "$OUT_BASE/$ABI"
  cp -f "$SRC" "$OUT_BASE/$ABI/librustgram_core.so"
  echo "    -> $OUT_BASE/$ABI/librustgram_core.so"

  if [ ! -f "$OUT_BASE/$ABI/libtdjson.so" ]; then
    MISSING_TDJSON+=("$ABI")
  fi
done

if [ "${#MISSING_TDJSON[@]}" -gt 0 ]; then
  echo ""
  echo "NOTE: libtdjson.so is missing for: ${MISSING_TDJSON[*]}"
  echo "      The APK will build but the app will report 'cannot load libtdjson.so'."
  echo "      Run scripts/fetch-tdlib.sh first (see README.md)."
fi

echo "==> done ($PROFILE)"

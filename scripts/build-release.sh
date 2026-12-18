#!/usr/bin/env bash
#
# Local signed release build.
#
#   1. Put TDLib in place:   TDJSON_DIR=... scripts/fetch-tdlib.sh
#   2. Create keystore.properties in the project root:
#        storeFile=release.jks
#        storePassword=...
#        keyAlias=...
#        keyPassword=...
#   3. scripts/build-release.sh
#
# Produces app/build/outputs/apk/release/app-release.apk and prints its size.

set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

ABIS="${ABIS:-arm64-v8a,armeabi-v7a}"

if [ ! -f keystore.properties ]; then
  echo "ERROR: keystore.properties not found in $ROOT." >&2
  echo "       Without it Gradle produces an unsigned APK that cannot be installed." >&2
  exit 1
fi

for ABI in ${ABIS//,/ }; do
  if [ ! -f "app/src/main/jniLibs/$ABI/libtdjson.so" ]; then
    echo "ERROR: app/src/main/jniLibs/$ABI/libtdjson.so is missing." >&2
    echo "       Run scripts/fetch-tdlib.sh first." >&2
    exit 1
  fi
done

echo "==> Rust core (release) for $ABIS"
bash scripts/build-rust.sh release "$ABIS"

echo "==> Gradle assembleRelease"
./gradlew --no-daemon assembleRelease -PrustProfile=release -Prustgram.abiList="$ABIS"

APK="app/build/outputs/apk/release/app-release.apk"
if [ ! -f "$APK" ]; then
  echo "ERROR: $APK was not produced" >&2
  exit 1
fi

echo ""
echo "APK: $APK"
ls -lh "$APK" | awk '{print "size:", $5}'
echo ""
echo "Verify the signature before shipping:"
echo "  \$ANDROID_HOME/build-tools/<ver>/apksigner verify --print-certs $APK"

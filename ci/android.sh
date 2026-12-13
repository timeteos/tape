#!/usr/bin/env bash
# Run in a fresh checkout. Expo generates the native project from app.json.
set -euo pipefail
root="$(cd "$(dirname "$0")/.." && pwd)"
cd "$root/apps/mobile"
export CI=1 NODE_ENV=production EXPO_NO_TELEMETRY=1
bun install --frozen-lockfile
bun run expo prebuild --platform android --no-install
cd android
./gradlew --no-daemon :app:assembleRelease -PreactNativeArchitectures=arm64-v8a \
  --max-workers=2 '-Dorg.gradle.jvmargs=-Xmx2048m -XX:MaxMetaspaceSize=1024m'
mkdir -p "$root/dist"
cp app/build/outputs/apk/release/app-release.apk "$root/dist/tape-android-arm64.apk"

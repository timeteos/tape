#!/bin/bash
set -euo pipefail
export PATH="/opt/homebrew/bin:$HOME/.cargo/bin:$PATH"
ROOT="$(cd "$(dirname "$0")/../../../.." && pwd)"
OUT="$ROOT/apps/mobile/native/ios/build"
export CARGO_TARGET_DIR="$ROOT/target"
# Xcode exports the simulator SDK even while we build the device slice and host
# generator. Let the Rust toolchain select the SDK for each target instead.
unset SDKROOT
export IPHONEOS_DEPLOYMENT_TARGET=16.4
# libsql's parser builds a host executable even during cross compilation.
# Xcode's SDK selection must not leak into that macOS compiler invocation.
export HOST_CC="$(xcrun --sdk macosx --find clang)"
export HOST_CFLAGS="-isysroot $(xcrun --sdk macosx --show-sdk-path)"
export CFLAGS_aarch64_apple_darwin="$HOST_CFLAGS"
# BLAKE3 tracks CFLAGS but not deployment-target changes. Invalidate archives
# left by earlier builds without an explicit minimum OS; disable C LTO too.
export CFLAGS="${CFLAGS:-} -fno-lto"
cd "$ROOT"
mkdir -p "$OUT/generated"
for target in aarch64-apple-ios aarch64-apple-ios-sim; do
  cargo build --locked -p tape-mobile --features uniffi --release --target "$target"
done
cargo run --locked -p tape-uniffi-bindgen -- generate \
  --library "$CARGO_TARGET_DIR/aarch64-apple-ios/release/libtape_mobile.a" \
  --language swift --out-dir "$OUT/generated" --no-format
DOWNLOADER="$ROOT/crates/net/downloader/ios/build/generated"
mkdir -p "$DOWNLOADER"
cp "$OUT/generated/TapeDownloader.swift" "$OUT/generated/TapeDownloaderFFI.h" \
  "$OUT/generated/TapeDownloaderFFI.modulemap" "$DOWNLOADER/"
PLAYER="$ROOT/crates/media/player/ios/build/generated"
mkdir -p "$PLAYER"
cp "$OUT/generated/tape_player.swift" "$OUT/generated/tape_playerFFI.h" \
  "$OUT/generated/tape_playerFFI.modulemap" "$PLAYER/"
if cmp -s "$CARGO_TARGET_DIR/aarch64-apple-ios/release/libtape_mobile.a" "$OUT/TapeRust.xcframework/ios-arm64/libtape_mobile.a" && \
   cmp -s "$CARGO_TARGET_DIR/aarch64-apple-ios-sim/release/libtape_mobile.a" "$OUT/TapeRust.xcframework/ios-arm64-simulator/libtape_mobile.a"; then
  exit 0
fi
rm -rf "$OUT/TapeRust.xcframework"
xcrun xcodebuild -create-xcframework \
  -library "$CARGO_TARGET_DIR/aarch64-apple-ios/release/libtape_mobile.a" \
  -library "$CARGO_TARGET_DIR/aarch64-apple-ios-sim/release/libtape_mobile.a" \
  -output "$OUT/TapeRust.xcframework"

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
# Each pod that compiles generated bindings runs this before compiling, and
# Xcode may run them at once: one at a time, or one would remove the
# XCFramework or rewrite a binding while another reads it.
LOCK="$OUT/.build-rust.lock"
until mkdir "$LOCK" 2>/dev/null; do
  # A lock whose holder is gone (killed build) is taken over.
  if [ -f "$LOCK/pid" ] && ! kill -0 "$(cat "$LOCK/pid")" 2>/dev/null; then
    rm -rf "$LOCK"
  else
    sleep 1
  fi
done
echo $$ > "$LOCK/pid"
trap 'rm -rf "$LOCK"' EXIT
for target in aarch64-apple-ios aarch64-apple-ios-sim; do
  cargo build --locked -p tape-mobile --features uniffi --release --target "$target"
done
# A binding is copied only when it changed: its unchanged date spares Swift
# a recompilation.
update() { cmp -s "$1" "$2" || cp "$1" "$2"; }
FRESH="$OUT/generated.fresh"
rm -rf "$FRESH"
cargo run --locked -p tape-uniffi-bindgen -- generate \
  --library "$CARGO_TARGET_DIR/aarch64-apple-ios/release/libtape_mobile.a" \
  --language swift --out-dir "$FRESH" --no-format
for file in "$FRESH"/*; do update "$file" "$OUT/generated/${file##*/}"; done
rm -rf "$FRESH"
DOWNLOADER="$ROOT/crates/net/downloader/ios/build/generated"
mkdir -p "$DOWNLOADER"
for file in TapeDownloader.swift TapeDownloaderFFI.h TapeDownloaderFFI.modulemap; do
  update "$OUT/generated/$file" "$DOWNLOADER/$file"
done
RENDEZVOUS="$ROOT/crates/net/rendezvous/ios/build/generated"
mkdir -p "$RENDEZVOUS"
for file in TapeRendezvous.swift TapeRendezvousFFI.h TapeRendezvousFFI.modulemap; do
  update "$OUT/generated/$file" "$RENDEZVOUS/$file"
done
PLAYER="$ROOT/crates/media/player/ios/build/generated"
mkdir -p "$PLAYER"
for file in tape_player.swift tape_playerFFI.h tape_playerFFI.modulemap; do
  update "$OUT/generated/$file" "$PLAYER/$file"
done
if cmp -s "$CARGO_TARGET_DIR/aarch64-apple-ios/release/libtape_mobile.a" "$OUT/TapeRust.xcframework/ios-arm64/libtape_mobile.a" && \
   cmp -s "$CARGO_TARGET_DIR/aarch64-apple-ios-sim/release/libtape_mobile.a" "$OUT/TapeRust.xcframework/ios-arm64-simulator/libtape_mobile.a"; then
  exit 0
fi
rm -rf "$OUT/TapeRust.xcframework"
xcrun xcodebuild -create-xcframework \
  -library "$CARGO_TARGET_DIR/aarch64-apple-ios/release/libtape_mobile.a" \
  -library "$CARGO_TARGET_DIR/aarch64-apple-ios-sim/release/libtape_mobile.a" \
  -output "$OUT/TapeRust.xcframework"

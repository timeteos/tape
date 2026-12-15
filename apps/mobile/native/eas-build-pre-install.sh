#!/bin/bash
# Prepare the native toolchain before Expo runs CocoaPods or Gradle.
set -euo pipefail
case "${EAS_BUILD_PLATFORM:-}" in
  ios) targets=(aarch64-apple-ios aarch64-apple-ios-sim) ;;
  android)
    targets=(aarch64-linux-android)
    sudo apt-get update -qq
    sudo apt-get install -y --no-install-recommends openjdk-21-jdk-headless
    set-env JAVA_HOME /usr/lib/jvm/java-21-openjdk-amd64
    ;;
  *) exit 0 ;;
esac
if ! command -v rustup >/dev/null && [ ! -x "$HOME/.cargo/bin/rustup" ]; then
  curl --proto '=https' --tlsv1.2 -fsSL https://sh.rustup.rs | sh -s -- -y --profile minimal --default-toolchain none
fi
export PATH="$HOME/.cargo/bin:$PATH"
# Gradle starts in a later EAS phase and calls cargo by name.
if [ "$EAS_BUILD_PLATFORM" = android ]; then
  set-env PATH "$PATH"
fi
cd "$(dirname "$0")/../../.."
rustup target add "${targets[@]}"

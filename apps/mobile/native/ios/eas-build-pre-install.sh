#!/bin/bash
# EAS Build hook: install the pinned Rust toolchain and iOS targets that
# build-rust.sh needs during pod installation. EAS images ship without Rust.
set -euo pipefail
[ "${EAS_BUILD_PLATFORM:-}" = ios ] || exit 0
if ! command -v rustup >/dev/null && [ ! -x "$HOME/.cargo/bin/rustup" ]; then
  curl --proto '=https' --tlsv1.2 -fsSL https://sh.rustup.rs | sh -s -- -y --profile minimal --default-toolchain none
fi
export PATH="$HOME/.cargo/bin:$PATH"
# rust-toolchain.toml at the repository root selects the version.
cd "$(dirname "$0")/../../../.."
rustup target add aarch64-apple-ios aarch64-apple-ios-sim

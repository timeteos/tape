#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
cargo build --release --locked -p tape --bin tape --no-default-features
stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT
mkdir -p dist "$stage/tape/share/tape"
install -D -s -m755 "${CARGO_TARGET_DIR:-target}/release/tape" "$stage/tape/bin/tape"
cp -R assets "$stage/tape/share/tape/"
"$stage/tape/bin/tape" --version
tar -C "$stage" -czf "dist/tape-linux-$(uname -m).tar.gz" tape

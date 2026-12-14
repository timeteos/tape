#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
if [ -z "${TAPE_RELEASE_TAG:-}" ] && [ "${CI_COMMIT_BRANCH:-}" = "main" ] && [ -n "${CI_PIPELINE_IID:-}" ]; then
  version_date="$(printf '%s' "${CI_PIPELINE_CREATED_AT:-}" | cut -c1-10 | tr '-' '.')"
  [ -n "$version_date" ] || version_date="$(date -u +%Y.%m.%d)"
  export TAPE_RELEASE_TAG="v${TAPE_RELEASE_VERSION:-${version_date}-${CI_PIPELINE_IID}}"
fi
if [ -z "${TAPE_COMMIT_SHA:-}" ] && [ -n "${CI_COMMIT_SHA:-}" ]; then
  export TAPE_COMMIT_SHA="$CI_COMMIT_SHA"
fi
cargo build --release --locked -p tape --bin tape --no-default-features
stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT
mkdir -p dist "$stage/tape/share/tape"
install -D -s -m755 "${CARGO_TARGET_DIR:-target}/release/tape" "$stage/tape/bin/tape"
cp -R assets "$stage/tape/share/tape/"
"$stage/tape/bin/tape" --version
tar -C "$stage" -czf "dist/tape-linux-$(uname -m).tar.gz" tape

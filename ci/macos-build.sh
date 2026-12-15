#!/usr/bin/env bash
# Build the Developer ID signed DMG on an Apple Silicon Mac with Xcode and
# rustup. Needs TAPE_MACOS_SIGNING_P12_B64 and TAPE_MACOS_SIGNING_P12_PASSWORD.
# rcodesign signs with the .p12 directly, without a keychain. Writes
# dist/tape-macos-arm64.dmg; ci/macos.sh notarizes it.
set -euo pipefail
cd "$(dirname "$0")/.."
: "${TAPE_MACOS_SIGNING_P12_B64:?}" "${TAPE_MACOS_SIGNING_P12_PASSWORD:?}"
rcodesign_version=0.29.0
rcodesign_sha256=d1a532150adaf90048260d76359261aa716abafc45c53c5dc18845029184334a

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

archive="apple-codesign-$rcodesign_version-aarch64-apple-darwin"
curl -fsSL -o "$work/rcodesign.tar.gz" \
  "https://github.com/indygreg/apple-platform-rs/releases/download/apple-codesign%2F$rcodesign_version/$archive.tar.gz"
echo "$rcodesign_sha256  $work/rcodesign.tar.gz" | shasum -a 256 -c -
tar -xzf "$work/rcodesign.tar.gz" -C "$work"
export PATH="$work/$archive:$PATH"

(
  umask 077
  printf '%s' "$TAPE_MACOS_SIGNING_P12_B64" | base64 -D > "$work/signing.p12"
  printf '%s' "$TAPE_MACOS_SIGNING_P12_PASSWORD" > "$work/signing.password"
)
TAPE_MACOS_SIGN_P12="$work/signing.p12" TAPE_MACOS_SIGN_P12_PASSWORD_FILE="$work/signing.password" \
  bash apps/desktop/scripts/bundle-macos.sh --dmg

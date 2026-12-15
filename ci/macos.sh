#!/usr/bin/env bash
# Build the Developer ID signed, notarized DMG on an Apple Silicon Mac with
# Xcode and rustup. Needs TAPE_MACOS_SIGNING_P12_B64,
# TAPE_MACOS_SIGNING_P12_PASSWORD and TAPE_ASC_API_KEY_P8_B64. Signing and
# notarization use rcodesign with these files, without a keychain.
# Writes dist/tape-macos-arm64.dmg.
set -euo pipefail
cd "$(dirname "$0")/.."
: "${TAPE_MACOS_SIGNING_P12_B64:?}" "${TAPE_MACOS_SIGNING_P12_PASSWORD:?}" "${TAPE_ASC_API_KEY_P8_B64:?}"
asc_key_id="${TAPE_ASC_API_KEY_ID:-N44JJC5S4B}"
asc_issuer="${TAPE_ASC_ISSUER_ID:-ac01c9d8-69ec-4fd4-a56f-f6762c0aa588}"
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
  printf '%s' "$TAPE_ASC_API_KEY_P8_B64" | base64 -D > "$work/AuthKey.p8"
  rcodesign encode-app-store-connect-api-key -o "$work/asc-key.json" \
    "$asc_issuer" "$asc_key_id" "$work/AuthKey.p8"
)

TAPE_MACOS_SIGN_P12="$work/signing.p12" TAPE_MACOS_SIGN_P12_PASSWORD_FILE="$work/signing.password" \
  bash apps/desktop/scripts/bundle-macos.sh --dmg
dmg=dist/tape-macos-arm64.dmg

rcodesign notary-submit --api-key-file "$work/asc-key.json" --wait --staple "$dmg"
spctl --assess --type open --context context:primary-signature --verbose "$dmg"

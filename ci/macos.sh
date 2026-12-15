#!/usr/bin/env bash
# Build the signed, notarized macOS DMG from a Linux CI job. A Namespace Mac
# builds and signs it with ci/macos-build.sh and is destroyed straight after;
# notarization then waits on Apple from here, off the billed Mac.
# Needs NSC_OIDC_TOKEN (a GitLab ID token Namespace trusts), NSC_TENANT_ID,
# TAPE_MACOS_SIGNING_P12_B64, TAPE_MACOS_SIGNING_P12_PASSWORD and
# TAPE_ASC_API_KEY_P8_B64. Writes dist/tape-macos-arm64.dmg.
set -euo pipefail
cd "$(dirname "$0")/.."
: "${NSC_OIDC_TOKEN:?}" "${NSC_TENANT_ID:?}" "${TAPE_ASC_API_KEY_P8_B64:?}"
: "${TAPE_MACOS_SIGNING_P12_B64:?}" "${TAPE_MACOS_SIGNING_P12_PASSWORD:?}"
asc_key_id="${TAPE_ASC_API_KEY_ID:-N44JJC5S4B}"
asc_issuer="${TAPE_ASC_ISSUER_ID:-ac01c9d8-69ec-4fd4-a56f-f6762c0aa588}"
nsc_version=0.0.610
nsc_sha256=762d3c81c7a0c9e5a5083c6b4927bcffc53662d1047a8ae9c031f8a3677afc71
rcodesign_version=0.29.0
rcodesign_sha256=dbe85cedd8ee4217b64e9a0e4c2aef92ab8bcaaa41f20bde99781ff02e600002
dmg=dist/tape-macos-arm64.dmg

work="$(mktemp -d)"
instance=""
cleanup() {
  if [ -n "$instance" ]; then nsc destroy "$instance" --force || true; fi
  rm -rf "$work"
}
trap cleanup EXIT

fetch() { # url sha256 -> extracted into $work/bin
  curl -fsSL -o "$work/download.tar.gz" "$1"
  echo "$2  $work/download.tar.gz" | sha256sum -c -
  tar -xzf "$work/download.tar.gz" -C "$work/bin"
}
mkdir -p "$work/bin"
fetch "https://get.namespace.so/packages/nsc/v$nsc_version/nsc_${nsc_version}_linux_amd64.tar.gz" "$nsc_sha256"
archive="apple-codesign-$rcodesign_version-x86_64-unknown-linux-musl"
fetch "https://github.com/indygreg/apple-platform-rs/releases/download/apple-codesign%2F$rcodesign_version/$archive.tar.gz" "$rcodesign_sha256"
export PATH="$work/bin:$work/bin/$archive:$PATH"

nsc auth exchange-oidc-token --token "$NSC_OIDC_TOKEN" --tenant_id "$NSC_TENANT_ID"
# The deadline destroys the Mac even if this job dies before its cleanup.
nsc create --machine_type macos/arm64:6x14 --selectors macos.version=26.x --duration 20m \
  --purpose "Tape macOS DMG, pipeline ${CI_PIPELINE_ID:-local}" --cidfile "$work/instance" --wait_timeout 5m
instance="$(cat "$work/instance")"

sh_quote() {
  local sq="'\\''"
  printf "'%s'" "${1//\'/$sq}"
}

if [ -z "${TAPE_RELEASE_TAG:-}" ] && [ "${CI_COMMIT_BRANCH:-}" = "main" ] && [ -n "${CI_PIPELINE_IID:-}" ]; then
  version_date="$(printf '%s' "${CI_PIPELINE_CREATED_AT:-}" | cut -c1-10 | tr '-' '.')"
  [ -n "$version_date" ] || version_date="$(date -u +%Y.%m.%d)"
  TAPE_RELEASE_TAG="v${TAPE_RELEASE_VERSION:-${version_date}-${CI_PIPELINE_IID}}"
fi
if [ -z "${TAPE_COMMIT_SHA:-}" ]; then
  TAPE_COMMIT_SHA="${CI_COMMIT_SHA:-$(git rev-parse HEAD 2>/dev/null || true)}"
fi
if [ -n "${TAPE_RELEASE_TAG:-}" ] && [[ ! "$TAPE_RELEASE_TAG" =~ ^v?[0-9A-Za-z._-]+$ ]]; then
  echo "Invalid TAPE_RELEASE_TAG: $TAPE_RELEASE_TAG" >&2
  exit 1
fi
if [ -n "${TAPE_COMMIT_SHA:-}" ] && [[ ! "$TAPE_COMMIT_SHA" =~ ^[0-9a-fA-F]{7,64}$ ]]; then
  echo "Invalid TAPE_COMMIT_SHA: $TAPE_COMMIT_SHA" >&2
  exit 1
fi

git archive --format=tar HEAD | nsc ssh "$instance" -T -- 'mkdir tape && tar -x -C tape'
printf 'export TAPE_MACOS_SIGNING_P12_B64=%s TAPE_MACOS_SIGNING_P12_PASSWORD=%s TAPE_RELEASE_TAG=%s TAPE_COMMIT_SHA=%s TAPE_SEND_TELEMETRY=%s\n' \
  "$(sh_quote "$TAPE_MACOS_SIGNING_P12_B64")" \
  "$(sh_quote "$TAPE_MACOS_SIGNING_P12_PASSWORD")" \
  "$(sh_quote "${TAPE_RELEASE_TAG:-}")" \
  "$(sh_quote "${TAPE_COMMIT_SHA:-}")" \
  "$(sh_quote "${TAPE_SEND_TELEMETRY:-}")" |
  nsc ssh "$instance" -T -- 'umask 077 && cat > signing.env && cd tape && . ../signing.env && rm ../signing.env && bash ci/macos-build.sh'

mkdir -p dist
nsc ssh "$instance" -T -- "cat tape/$dmg" > "$dmg"
remote_sha="$(nsc ssh "$instance" -T -- "shasum -a 256 tape/$dmg" | cut -d' ' -f1)"
echo "$remote_sha  $dmg" | sha256sum -c -
nsc destroy "$instance" --force
instance=""

(
  umask 077
  printf '%s' "$TAPE_ASC_API_KEY_P8_B64" | base64 -d > "$work/AuthKey.p8"
  rcodesign encode-app-store-connect-api-key -o "$work/asc-key.json" \
    "$asc_issuer" "$asc_key_id" "$work/AuthKey.p8"
)
# Apple usually answers within minutes, but a team's first submissions can take longer.
rcodesign notary-submit --api-key-file "$work/asc-key.json" --max-wait-seconds 2400 --staple "$dmg"

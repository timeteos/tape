#!/usr/bin/env sh
# Sign release artifacts in dist/, upload them to the GitLab Generic Package
# Registry, and publish a GitLab Release with permanent download links.
set -eu

cd "$(dirname "$0")/.."

: "${CI_API_V4_URL:?}"
: "${CI_PROJECT_ID:?}"
: "${CI_COMMIT_SHA:?}"
: "${CI_COMMIT_SHORT_SHA:?}"
: "${CI_PIPELINE_IID:?}"
: "${CI_JOB_TOKEN:?}"
: "${TAPE_RELEASE_SIGNING_KEY_B64:?TAPE_RELEASE_SIGNING_KEY_B64 must be set on protected branches}"
: "${TAPE_RELEASE_SIGNING_RSA_KEY_B64:?TAPE_RELEASE_SIGNING_RSA_KEY_B64 must be set on protected branches}"

[ -d dist ] || { echo "Error: dist/ directory not found" >&2; exit 1; }
[ -f dist/tape-linux-x86_64.tar.gz ] || { echo "Error: dist/tape-linux-x86_64.tar.gz not found" >&2; exit 1; }
[ -f ci/release-signing.pub ] || { echo "Error: ci/release-signing.pub not found" >&2; exit 1; }
[ -f ci/release-signing-rsa.pub ] || { echo "Error: ci/release-signing-rsa.pub not found" >&2; exit 1; }

version_date="$(printf '%s' "${CI_PIPELINE_CREATED_AT:-}" | cut -c1-10 | tr '-' '.')"
if [ -z "$version_date" ]; then
  version_date="$(date -u +%Y.%m.%d)"
fi
version="${TAPE_RELEASE_VERSION:-${version_date}-${CI_PIPELINE_IID}}"
tag="v${version}"

# Idempotent retry: skip if this pipeline's release already exists.
if curl --silent --fail --header "JOB-TOKEN: ${CI_JOB_TOKEN}" \
  "${CI_API_V4_URL}/projects/${CI_PROJECT_ID}/releases/${tag}" >/dev/null 2>&1; then
  echo "Release ${tag} already exists; skipping."
  exit 0
fi

# Collect all release artifacts in dist/ (excluding previous manifests/signatures).
rm -f dist/SHA512SUMS dist/SHA512SUMS.sig dist/SHA512SUMS.rsa.sig
artifact_list="$(mktemp)"
tmp_dir="$(mktemp -d)"
cleanup() {
  rm -rf "$tmp_dir" "$artifact_list"
}
trap 'cleanup' EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

(
  cd dist
  for path in tape-* *.dmg; do
    [ -f "$path" ] || continue
    printf '%s\n' "$path"
  done | LC_ALL=C sort -u
) > "$artifact_list"

[ -s "$artifact_list" ] || { echo "Error: no release artifacts found in dist/" >&2; exit 1; }

# Generate combined SHA-512 manifest (CNSA 2.0) with signed release metadata
# so clients can verify the tag and commit against rollback attacks.
(
  cd dist
  printf '# tape-release: %s %s\n' "$tag" "$CI_COMMIT_SHA" > SHA512SUMS
  while IFS= read -r name; do
    sha512sum "$name"
  done < "$artifact_list" >> SHA512SUMS
)

# Sign SHA512SUMS with the ML-DSA-87 (FIPS 204 / CNSA 2.0) private key and verify with the committed public key.
(
  umask 077
  printf '%s' "$TAPE_RELEASE_SIGNING_KEY_B64" | base64 -d > "$tmp_dir/private.pem"
)
openssl pkeyutl -sign -inkey "$tmp_dir/private.pem" -rawin \
  -in dist/SHA512SUMS -out dist/SHA512SUMS.sig
rm -f "$tmp_dir/private.pem"

openssl pkeyutl -verify -pubin -inkey ci/release-signing.pub -rawin \
  -in dist/SHA512SUMS -sigfile dist/SHA512SUMS.sig

# Also sign SHA512SUMS with RSA-8192 (PSS + SHA-512) as a fallback for OpenSSL < 3.5.
(
  umask 077
  printf '%s' "$TAPE_RELEASE_SIGNING_RSA_KEY_B64" | base64 -d > "$tmp_dir/private-rsa.pem"
)
openssl dgst -sha512 -sigopt rsa_padding_mode:pss -sigopt rsa_pss_saltlen:digest \
  -sign "$tmp_dir/private-rsa.pem" -out dist/SHA512SUMS.rsa.sig dist/SHA512SUMS
rm -f "$tmp_dir/private-rsa.pem"

openssl dgst -sha512 -sigopt rsa_padding_mode:pss -sigopt rsa_pss_saltlen:digest \
  -verify ci/release-signing-rsa.pub -signature dist/SHA512SUMS.rsa.sig dist/SHA512SUMS

pkg_base="${CI_API_V4_URL}/projects/${CI_PROJECT_ID}/packages/generic/tape/${version}"

upload_file() {
  name="$1"
  echo "Uploading ${name} to package tape/${version}..."
  curl --fail-with-body --silent --show-error \
    --header "JOB-TOKEN: ${CI_JOB_TOKEN}" \
    --upload-file "dist/${name}" \
    "${pkg_base}/${name}" >/dev/null
}

links_json="[]"
add_link() {
  name="$1"
  link_type="$2"
  links_json="$(jq -n \
    --argjson links "$links_json" \
    --arg name "$name" \
    --arg url "${pkg_base}/${name}" \
    --arg path "/${name}" \
    --arg type "$link_type" \
    '$links + [{name: $name, url: $url, direct_asset_path: $path, link_type: $type}]')"
}

while IFS= read -r name; do
  upload_file "$name"
  add_link "$name" "package"
done < "$artifact_list"

upload_file "SHA512SUMS"
add_link "SHA512SUMS" "other"

upload_file "SHA512SUMS.sig"
add_link "SHA512SUMS.sig" "other"

upload_file "SHA512SUMS.rsa.sig"
add_link "SHA512SUMS.rsa.sig" "other"

description="Automated release from \`main\` (\`${CI_COMMIT_SHORT_SHA}\`).

### Install on Linux (x86_64)

\`\`\`sh
curl -fsSL https://gitlab.com/timete_OS/tape/-/raw/main/website/install.sh | sh
\`\`\`

### Verify manually

With OpenSSL 3.5+ (CNSA 2.0: ML-DSA-87 + SHA-512):

\`\`\`sh
curl -fsSLO https://gitlab.com/timete_OS/tape/-/raw/main/ci/release-signing.pub
openssl pkeyutl -verify -pubin -inkey release-signing.pub -rawin -in SHA512SUMS -sigfile SHA512SUMS.sig
sha512sum -c --ignore-missing SHA512SUMS
\`\`\`

Fallback for older OpenSSL (< 3.5, RSA-8192 PSS + SHA-512):

\`\`\`sh
curl -fsSLO https://gitlab.com/timete_OS/tape/-/raw/main/ci/release-signing-rsa.pub
openssl dgst -sha512 -sigopt rsa_padding_mode:pss -sigopt rsa_pss_saltlen:digest -verify release-signing-rsa.pub -signature SHA512SUMS.rsa.sig SHA512SUMS
sha512sum -c --ignore-missing SHA512SUMS
\`\`\`"

payload="$(jq -n \
  --arg name "Tape ${tag}" \
  --arg tag "$tag" \
  --arg ref "$CI_COMMIT_SHA" \
  --arg desc "$description" \
  --argjson links "$links_json" \
  '{name: $name, tag_name: $tag, ref: $ref, description: $desc, assets: {links: $links}}')"

echo "Creating GitLab release ${tag}..."
curl --fail-with-body --silent --show-error \
  --request POST \
  --header "JOB-TOKEN: ${CI_JOB_TOKEN}" \
  --header "Content-Type: application/json" \
  --data "$payload" \
  "${CI_API_V4_URL}/projects/${CI_PROJECT_ID}/releases" >/dev/null

echo "Published release ${tag}."

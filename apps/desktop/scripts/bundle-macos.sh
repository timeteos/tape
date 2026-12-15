#!/usr/bin/env bash
# Build a local ad-hoc signed app with the identity required by UserNotifications.
# With TAPE_MACOS_SIGN_P12 (a Developer ID Application .p12) and
# TAPE_MACOS_SIGN_P12_PASSWORD_FILE, rcodesign signs the app and DMG for
# notarization instead; ci/macos.sh does so and notarizes the DMG.
set -euo pipefail
if [[ "$(uname -s)" != Darwin ]]; then
  echo "This script requires macOS and Xcode command-line tools." >&2
  exit 1
fi
repo_root="$(cd "$(dirname "$0")/../../.." && pwd)"
cd "$repo_root"
case "${1:-}" in
  "") profile=debug; cargo build --locked -p tape ;;
  --dmg) profile=release; cargo build --release --locked -p tape --no-default-features ;;
  *) echo "Usage: $0 [--dmg]" >&2; exit 2 ;;
esac
bundle_path="$repo_root/target/desktop/Tape.app"
sign() {
  if [[ -n "${TAPE_MACOS_SIGN_P12:-}" ]]; then
    rcodesign sign --p12-file "$TAPE_MACOS_SIGN_P12" \
      --p12-password-file "$TAPE_MACOS_SIGN_P12_PASSWORD_FILE" --for-notarization "$1"
  else
    codesign --force --deep --sign - "$1"
  fi
}
mkdir -p "$bundle_path/Contents/MacOS" "$bundle_path/Contents/Resources"
cp "${CARGO_TARGET_DIR:-target}/$profile/tape" "$bundle_path/Contents/MacOS/tape"
cp -R assets "$bundle_path/Contents/Resources/"
icon_work="$(mktemp -d)"
trap 'rm -rf "$icon_work"' EXIT
iconset="$icon_work/Tape.iconset"
mkdir -p "$iconset"
for size in 16 32 128 256 512; do
  sips -z "$size" "$size" assets/brand/tape-macos.png --out "$iconset/icon_${size}x${size}.png" >/dev/null
  double=$((size * 2))
  sips -z "$double" "$double" assets/brand/tape-macos.png --out "$iconset/icon_${size}x${size}@2x.png" >/dev/null
done
iconutil -c icns "$iconset" -o "$bundle_path/Contents/Resources/Tape.icns"
raw_version="${TAPE_RELEASE_TAG:-}"
raw_version="${raw_version#v}"
# Both CFBundleShortVersionString and CFBundleVersion must be 1-3 dot-separated
# integers; prefix CalVer build numbers with 0 so SemVer 1.0.0+ stays monotonic.
if [[ "$raw_version" =~ ^([0-9]{4})\.([0-9]{2})\.([0-9]{2})-([0-9]+)$ ]]; then
  short_version="${BASH_REMATCH[1]}.${BASH_REMATCH[2]}.${BASH_REMATCH[3]}"
  bundle_version="0.${BASH_REMATCH[1]}${BASH_REMATCH[2]}${BASH_REMATCH[3]}.${BASH_REMATCH[4]}"
elif [[ "$raw_version" =~ ^[0-9]+(\.[0-9]+){0,2}$ ]]; then
  short_version="$raw_version"
  bundle_version="$raw_version"
else
  short_version="0.0.0"
  bundle_version="0"
fi
cat > "$bundle_path/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>CFBundleIdentifier</key><string>com.tape.desktop</string>
  <key>CFBundleName</key><string>Tape</string>
  <key>CFBundleDisplayName</key><string>Tape</string>
  <key>CFBundleExecutable</key><string>tape</string>
  <key>CFBundleIconFile</key><string>Tape</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleVersion</key><string>${bundle_version}</string>
  <key>CFBundleShortVersionString</key><string>${short_version}</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>LSAppNapIsDisabled</key><true/>
  <key>NSLocalNetworkUsageDescription</key><string>Tape plays to AirPlay speakers on your network.</string>
</dict></plist>
PLIST
sign "$bundle_path"
if [[ "$profile" == release ]]; then
  "$bundle_path/Contents/MacOS/tape" --version
  mkdir -p dist "$icon_work/image"
  ditto "$bundle_path" "$icon_work/image/Tape.app"
  ln -s /Applications "$icon_work/image/Applications"
  dmg="dist/tape-macos-$(uname -m).dmg"
  hdiutil create -ov -format UDZO -volname Tape -srcfolder "$icon_work/image" "$dmg"
  if [[ -n "${TAPE_MACOS_SIGN_P12:-}" ]]; then sign "$dmg"; fi
  exit 0
fi
# Launch Services keeps the icon it first saw at this path; register the bundle again.
lsregister=/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister
"$lsregister" -u "$bundle_path" || true
if ! "$lsregister" -f -R "$bundle_path"; then
  echo "Built and signed, but not registered: Finder may show an old icon." >&2
fi
echo "Built $bundle_path"
echo "Launch with: open \"$bundle_path\""

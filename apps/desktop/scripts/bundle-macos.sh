#!/usr/bin/env bash
# Build a local ad-hoc signed app with the identity required by UserNotifications.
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
cat > "$bundle_path/Contents/Info.plist" <<'PLIST'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>CFBundleIdentifier</key><string>com.tape.desktop</string>
  <key>CFBundleName</key><string>Tape</string>
  <key>CFBundleDisplayName</key><string>Tape</string>
  <key>CFBundleExecutable</key><string>tape</string>
  <key>CFBundleIconFile</key><string>Tape</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleVersion</key><string>1</string>
  <key>CFBundleShortVersionString</key><string>0.0.0</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>LSAppNapIsDisabled</key><true/>
  <key>NSLocalNetworkUsageDescription</key><string>Tape plays to AirPlay speakers on your network.</string>
</dict></plist>
PLIST
codesign --force --deep --sign - "$bundle_path"
if [[ "$profile" == release ]]; then
  mkdir -p dist "$icon_work/image"
  ditto "$bundle_path" "$icon_work/image/Tape.app"
  ln -s /Applications "$icon_work/image/Applications"
  hdiutil create -ov -format UDZO -volname Tape -srcfolder "$icon_work/image" "dist/tape-macos-$(uname -m).dmg"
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

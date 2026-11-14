#!/usr/bin/env bash
# Build Tape and add it to the desktop's app list, with its icon, for the current user.
# The window's app_id (src/lib.rs) must match the desktop file's name: that is how
# Wayland compositors find the icon.
set -euo pipefail
if [[ "$(uname -s)" != Linux ]]; then
  echo "This script requires Linux." >&2
  exit 1
fi
repo_root="$(cd "$(dirname "$0")/../../.." && pwd)"
cd "$repo_root"
cargo build --release -p tape
app_id=com.timo_obrecht.tape
data="${XDG_DATA_HOME:-$HOME/.local/share}"
install -Dm644 assets/brand/tape.svg "$data/icons/hicolor/scalable/apps/$app_id.svg"
# Icon themes only rescan when the theme folder itself changes, not its subfolders.
touch "$data/icons/hicolor"
# The binary stays in target/: it reads its UI assets from the repo.
install -Dm644 /dev/stdin "$data/applications/$app_id.desktop" <<DESKTOP
[Desktop Entry]
Type=Application
Name=Tape
Comment=Your music library, on all your devices
Exec=$repo_root/target/release/tape
Icon=$app_id
StartupWMClass=$app_id
Categories=AudioVideo;Audio;Player;
DESKTOP
update-desktop-database "$data/applications" 2>/dev/null || true
echo "Installed $data/applications/$app_id.desktop"

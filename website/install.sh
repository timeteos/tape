#!/usr/bin/env sh
# Install or update Tape on Linux (x86_64) in standard XDG user directories:
#   Binary:   ~/.local/bin/tape
#   Assets:   ~/.local/share/tape/assets
#   Data:     ~/.local/share/tape/ (library database & files, managed by Tape)
#   Icon:     ~/.local/share/icons/hicolor/scalable/apps/com.timo_obrecht.tape.svg
#   Launcher: ~/.local/share/applications/com.timo_obrecht.tape.desktop
#
# Usage:
#   curl -fsSL https://gitlab.com/timete_OS/tape/-/raw/main/website/install.sh | sh
#   curl -fsSL https://gitlab.com/timete_OS/tape/-/raw/main/website/install.sh | sh -s -- --uninstall
#
# Environment variables:
#   TAPE_VERSION  Release tag to install (default: latest)
#   TAPE_BIN_DIR  Binary install directory (default: $HOME/.local/bin)
#   XDG_DATA_HOME Data directory (default: $HOME/.local/share)
#   TAPE_ARCHIVE  Path to a local tape-linux-*.tar.gz archive (skips download/signature check)

set -eu

APP_ID="com.timo_obrecht.tape"
RELEASE_BASE_URL="${TAPE_RELEASE_BASE_URL:-https://gitlab.com/timete_OS/tape/-/releases}"
TAPE_VERSION="${TAPE_VERSION:-latest}"
BIN_DIR="${TAPE_BIN_DIR:-$HOME/.local/bin}"
case "${XDG_DATA_HOME:-}" in
  /*) DATA_HOME="$XDG_DATA_HOME" ;;
  *) DATA_HOME="$HOME/.local/share" ;;
esac
BIN_PATH="$BIN_DIR/tape"
APP_DATA_DIR="$DATA_HOME/tape"
ASSETS_DIR="$APP_DATA_DIR/assets"
ICON_PATH="$DATA_HOME/icons/hicolor/scalable/apps/$APP_ID.svg"
DESKTOP_PATH="$DATA_HOME/applications/$APP_ID.desktop"

# Matches ci/release-signing.pub in the repository (ML-DSA-87 / FIPS 204 / CNSA 2.0).
RELEASE_SIGNING_PUB='-----BEGIN PUBLIC KEY-----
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
2pCHFXsdda/pk4mBKaEm19HWBnJL+Q==
-----END PUBLIC KEY-----'

# Matches ci/release-signing-rsa.pub in the repository (RSA-8192 fallback for OpenSSL < 3.5).
RELEASE_SIGNING_RSA_PUB='-----BEGIN PUBLIC KEY-----
MIIEIjANBgkqhkiG9w0BAQEFAAOCBA8AMIIECgKCBAEAvi/lu5pMZmcmU442Wrx8
cXeEpJWmeIOXrQgLdI8ZGQurM7c0jhXO47l7//L85DFsXnBHeaTJTTQReypQjm03
QWT1EaBmo5tKQgIG/OnR8/Xc70Nmo0nTGjbMiTNnqGRy1XOF2Et5Cjn4ZWEQCSVZ
ZqccB75qj5Ons7zUtpUqPXp2m8612N1zRazhsSkRJOMBC0tz/WylMU5qED56bIRl
zj43SbpSdA9EvTxN3cH+cYEkoq6C9yGtyvkivWsYNzz7fWb7AbNHN3OMTwqrb68i
Ebos4rgwbdUB25m97fs1mdQCSO4TMhjUZd67O+wycFIgiXkHhAronR8fqz+8DuG/
JROxUtDlSr9RqQNaTKkn7HBdWCdR57MAisLPkHLZP7uj0bA7KBiR1J+9obaNekcq
xNqnVI6EthAB+FsxnqmI2LzEMYXgkbfi8efdc7ceEaG0dPqzfqB7qtvKaEeLgB4D
oeKUV6EifNj5FDFIoAZVElrVYh0I9HEUncxeEdsT79GBE+cukDaTX+cJEz6v+WpG
et0EKfUCBqZMy7v8wKFrijEvUt20cdcQkb8nAVqjaHed24CZjHvQPVLnH6Ce7hCn
M67ZWlgp3rNGQrZ9Z5OqjMdpjb9kCYhHnrqCjVPbwozpMBH2OjaGZ1Tohwvo8hH/
wwYM/xxFc2OF1Htbx0GobQ+W7BxCQ0BVKRo0NSxh3NbtRdaIfeDxDwuge+awjqhY
d0zxaoTsKYjuP7EM+Uo1vNj9UHfOlxC7U2kJiTQWJuhGcg7odcspDKUQP9jhbDAk
VnvAJSFSjIj72YWmRwYq81xxI0gkRFzGojAXowDx4OLpDBKNZaMXeHFHzsvjEwto
j6HlV2qARfOiWN2NK8w724xwTla6etu0mb8G2dgsoUjt0Xgh8G3Wiuy23AjjNTXs
i56HrHr6bqZ8FcdiHqKKOUDY9XMsakjPWt5BXXL33WAcx7YIfgJPW2u1Gmh4F5k0
6M1DeCCcm+bH6rLKyyDoHzKPfeY7NvJC/4Wd4+vmrt0TadUJ79YDXqvWh0cmjbte
WJQD/YrJNIghG2OQQOXpSLdvMOgA/eWovbNOre90B2RWKTS8oQ9LwjOa+INZRhC8
xzawW1w2RrWGe+k2tDxC3+ydxAzHbZ4ptYPa9GGg9do2w1+PQNKlzGI1bqkyx2jm
l2NaWxKyZg85Y9zjAXpO8sL++P3F2UTOIffxwfc4T4H3796gG7k6TkwtL05kS0Mm
dFkXsAJwic3WQPRraIQYwRPHrS0siioArRdjzI54JYPfwdA7oZbWQ0cyWhQiPLGo
ncHvqIpcsge4iAm3rNxi93nqnwRgZL8q9SmUOjSdWNkwSyl7TxLQsZeu1taZk6Ln
/QIDAQAB
-----END PUBLIC KEY-----'

say() {
  printf '%s\n' "$*"
}

die() {
  printf 'Error: %s\n' "$*" >&2
  exit 1
}

need_cmd() {
  command -v "$1" >/dev/null 2>&1 || die "required command '$1' not found"
}

download() {
  url="$1"
  dest="$2"
  if command -v curl >/dev/null 2>&1; then
    curl -fsSL --retry 2 -o "$dest" "$url"
  elif command -v wget >/dev/null 2>&1; then
    wget -qO "$dest" "$url"
  else
    die "either 'curl' or 'wget' is required to download Tape"
  fi
}

uninstall_tape() {
  rm -f "$BIN_PATH" "$DESKTOP_PATH" "$ICON_PATH"
  rm -rf "$ASSETS_DIR"
  rmdir "$APP_DATA_DIR" 2>/dev/null || true
  if [ -d "$DATA_HOME/icons/hicolor" ]; then
    touch "$DATA_HOME/icons/hicolor"
  fi
  if command -v update-desktop-database >/dev/null 2>&1 && [ -d "$DATA_HOME/applications" ]; then
    update-desktop-database "$DATA_HOME/applications" 2>/dev/null || true
  fi
  say "Uninstalled Tape."
  if [ -d "$APP_DATA_DIR" ]; then
    say "Your library data in $APP_DATA_DIR was not removed."
  fi
}

main() {
  action="install"
  for arg in "$@"; do
    case "$arg" in
      --uninstall) action="uninstall" ;;
      -h|--help)
        sed -n '2,18p' "$0" 2>/dev/null || say "Usage: sh install.sh [--uninstall]"
        exit 0
        ;;
      *)
        die "unknown option: $arg"
        ;;
    esac
  done

  if [ "$(uname -s)" != "Linux" ]; then
    die "this installer is for Linux only"
  fi

  if [ "$action" = "uninstall" ]; then
    uninstall_tape
    exit 0
  fi

  arch="$(uname -m)"
  if [ "$arch" != "x86_64" ]; then
    die "prebuilt Linux builds are currently x86_64 only (detected: $arch). See README.md to build from source."
  fi

  need_cmd tar
  need_cmd mktemp

  tmp_dir="$(mktemp -d)"
  cleanup() {
    rm -rf "$tmp_dir"
  }
  trap 'cleanup' EXIT
  trap 'exit 130' INT
  trap 'exit 143' TERM

  archive_name="tape-linux-$arch.tar.gz"
  archive_path="$tmp_dir/$archive_name"

  if [ -n "${TAPE_ARCHIVE:-}" ]; then
    [ -f "$TAPE_ARCHIVE" ] || die "archive not found: $TAPE_ARCHIVE"
    say "Installing Tape from $TAPE_ARCHIVE..."
    cp "$TAPE_ARCHIVE" "$archive_path"
  else
    need_cmd sha512sum
    need_cmd openssl
    if [ "$TAPE_VERSION" = "latest" ]; then
      downloads_url="$RELEASE_BASE_URL/permalink/latest/downloads"
    else
      downloads_url="$RELEASE_BASE_URL/$TAPE_VERSION/downloads"
    fi

    say "Downloading Tape ($arch, release: $TAPE_VERSION)..."
    download "$downloads_url/$archive_name" "$archive_path" \
      || die "failed to download $archive_name from $downloads_url"
    download "$downloads_url/SHA512SUMS" "$tmp_dir/SHA512SUMS" \
      || die "failed to download SHA512SUMS"

    if openssl list -signature-algorithms 2>/dev/null | grep -qi 'ML-DSA-87'; then
      download "$downloads_url/SHA512SUMS.sig" "$tmp_dir/SHA512SUMS.sig" \
        || die "failed to download SHA512SUMS.sig"
      printf '%s\n' "$RELEASE_SIGNING_PUB" > "$tmp_dir/release-signing.pub"
      openssl pkeyutl -verify -pubin -inkey "$tmp_dir/release-signing.pub" -rawin \
        -in "$tmp_dir/SHA512SUMS" -sigfile "$tmp_dir/SHA512SUMS.sig" >/dev/null \
        || die "ML-DSA-87 signature verification failed for SHA512SUMS"
    else
      printf 'Warning: your OpenSSL (%s) does not support post-quantum ML-DSA-87 (OpenSSL 3.5+ required).\n' \
        "$(openssl version 2>/dev/null || echo unknown)" >&2
      printf 'Warning: falling back to classical RSA-8192 (PSS + SHA-512) signature verification.\n' >&2
      download "$downloads_url/SHA512SUMS.rsa.sig" "$tmp_dir/SHA512SUMS.rsa.sig" \
        || die "failed to download SHA512SUMS.rsa.sig"
      printf '%s\n' "$RELEASE_SIGNING_RSA_PUB" > "$tmp_dir/release-signing-rsa.pub"
      openssl dgst -sha512 -sigopt rsa_padding_mode:pss -sigopt rsa_pss_saltlen:digest \
        -verify "$tmp_dir/release-signing-rsa.pub" -signature "$tmp_dir/SHA512SUMS.rsa.sig" \
        "$tmp_dir/SHA512SUMS" >/dev/null \
        || die "RSA-8192 signature verification failed for SHA512SUMS"
    fi

    grep "  $archive_name\$" "$tmp_dir/SHA512SUMS" > "$tmp_dir/expected.sha512" \
      || die "$archive_name was not listed in SHA512SUMS"
    (cd "$tmp_dir" && sha512sum -c expected.sha512 >/dev/null) \
      || die "SHA-512 verification failed for $archive_name"
  fi

  mkdir -p "$tmp_dir/extract"
  tar -xzf "$archive_path" -C "$tmp_dir/extract"

  [ -x "$tmp_dir/extract/tape/bin/tape" ] \
    || die "archive is missing tape/bin/tape"
  [ -f "$tmp_dir/extract/tape/share/tape/assets/brand/tape.svg" ] \
    || die "archive is missing tape/share/tape/assets/brand/tape.svg"

  mkdir -p "$BIN_DIR" "$APP_DATA_DIR" "$(dirname "$ICON_PATH")" "$(dirname "$DESKTOP_PATH")"

  # Replace assets atomically without touching library data in $APP_DATA_DIR.
  stage_assets="$APP_DATA_DIR/.assets-new.$$"
  backup_assets="$APP_DATA_DIR/.assets-old.$$"
  rm -rf "$stage_assets" "$backup_assets"
  mv "$tmp_dir/extract/tape/share/tape/assets" "$stage_assets"

  if [ -e "$ASSETS_DIR" ]; then
    mv "$ASSETS_DIR" "$backup_assets"
  fi
  if mv "$stage_assets" "$ASSETS_DIR"; then
    rm -rf "$backup_assets"
  else
    if [ -e "$backup_assets" ]; then
      mv "$backup_assets" "$ASSETS_DIR"
    fi
    rm -rf "$stage_assets"
    die "failed to install assets into $ASSETS_DIR"
  fi

  # Replace binary atomically (safe even if Tape is currently running).
  stage_bin="$BIN_DIR/.tape-new.$$"
  cp "$tmp_dir/extract/tape/bin/tape" "$stage_bin"
  chmod 755 "$stage_bin"
  mv -f "$stage_bin" "$BIN_PATH"

  cp "$ASSETS_DIR/brand/tape.svg" "$ICON_PATH"
  chmod 644 "$ICON_PATH"
  # Icon themes rescan when the theme root directory's mtime changes.
  touch "$DATA_HOME/icons/hicolor"

  # Escape Exec value per Freedesktop Desktop Entry Spec (%, \, ", `, $).
  escaped_bin="$(printf '%s' "$BIN_PATH" | sed -e 's/\\/\\\\/g' -e 's/"/\\"/g' -e 's/`/\\`/g' -e 's/\$/\\$/g' -e 's/%/%%/g')"
  case "$BIN_PATH" in
    *[[:space:]\"\`\$\\\'\&\;\<\>\~\|\*\?\(\)\{\}\[\]%]*) exec_entry="\"$escaped_bin\"" ;;
    *) exec_entry="$escaped_bin" ;;
  esac

  cat > "$DESKTOP_PATH" <<EOF
[Desktop Entry]
Type=Application
Name=Tape
Comment=Your music library, on all your devices
Exec=$exec_entry
Icon=$APP_ID
StartupWMClass=$APP_ID
Categories=AudioVideo;Audio;Player;
EOF
  chmod 644 "$DESKTOP_PATH"

  if command -v update-desktop-database >/dev/null 2>&1; then
    update-desktop-database "$DATA_HOME/applications" 2>/dev/null || true
  fi

  installed_version="$("$BIN_PATH" --version 2>/dev/null || true)"
  if [ -n "$installed_version" ]; then
    say "Installed $installed_version"
  else
    say "Installed Tape"
  fi
  say "  Binary:   $BIN_PATH"
  say "  Assets:   $ASSETS_DIR"
  say "  Data:     $APP_DATA_DIR"
  say "  Launcher: $DESKTOP_PATH"

  case ":${PATH:-}:" in
    *":$BIN_DIR:"*) ;;
    *)
      say ""
      say "Note: $BIN_DIR is not in your PATH. To run 'tape' from a terminal, add:"
      say "  export PATH=\"$BIN_DIR:\$PATH\""
      ;;
  esac

  if [ -z "${WAYLAND_DISPLAY:-}" ] && [ "${XDG_SESSION_TYPE:-}" != "wayland" ]; then
    say ""
    say "Note: Tape requires a Wayland session on Linux."
  fi
}

main "$@"

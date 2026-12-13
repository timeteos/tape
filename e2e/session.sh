#!/bin/sh
set -eu

# Only fault-injection runs have a separate, bounded audio filesystem.
if [ -d /tmp/tape-media ]; then
    mkdir -p "$HOME/.local/share/tape"
    echo /tmp/tape-media > "$HOME/.local/share/tape/files-dir"
fi

if [ -d /testdata ]; then
    mkdir -p "$HOME/.config/gtk-3.0"
    printf 'file:///testdata Tape fixtures\n' > "$HOME/.config/gtk-3.0/bookmarks"
fi

env -u WAYLAND_DISPLAY sway --config /etc/tape-e2e/sway.conf &
compositor=$!
trap 'kill "$compositor" 2>/dev/null || true' EXIT

wait_for() {
    for attempt in $(seq 1 100); do
        if "$@"; then
            return
        fi
        kill -0 "$compositor" 2>/dev/null || break
        sleep 0.1
    done
    echo "Timed out waiting for $*" >&2
    exit 1
}

compositor_ready() {
    swaymsg -t get_outputs >/dev/null 2>&1 && [ -S "$XDG_RUNTIME_DIR/$WAYLAND_DISPLAY" ]
}

pointer_ready() {
    swaymsg -t get_inputs | grep -q wlr_virtual_pointer_v1
}

wait_for compositor_ready
virtual-pointer &
wait_for pointer_ready

/opt/tape/bin/tape "$@" &
app=$!
trap 'kill "$app" "$compositor" 2>/dev/null || true' TERM INT
wait "$app"

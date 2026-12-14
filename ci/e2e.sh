#!/usr/bin/env bash
set -euo pipefail

cd "$(dirname "$0")/.."
root="$PWD"

if ! command -v docker >/dev/null 2>&1 || ! command -v ffmpeg >/dev/null 2>&1 || ! command -v git >/dev/null 2>&1; then
    apt-get update -qq
    DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends \
        ca-certificates curl docker.io ffmpeg git
fi

if ! command -v uv >/dev/null 2>&1; then
    curl -LsSf https://astral.sh/uv/install.sh | sh
    export PATH="$HOME/.local/bin:$PATH"
fi

# Wait for Docker-in-Docker daemon when running in CI.
for _ in $(seq 1 30); do
    if docker info >/dev/null 2>&1; then
        break
    fi
    sleep 1
done
docker info >/dev/null

# Keep temporary files inside the workspace so Docker-in-Docker can bind-mount them.
tmp_root="$root/.e2e-tmp"
rm -rf "$tmp_root"
mkdir -p "$tmp_root"
trap 'rm -rf "$tmp_root"' EXIT
export TMPDIR="$tmp_root"

bin="${BIN:-}"
if [ -z "$bin" ]; then
    archive="$(ls "$root"/dist/tape-linux-*.tar.gz 2>/dev/null | head -n 1 || true)"
    if [ -n "$archive" ]; then
        tar -C "$tmp_root" -xzf "$archive"
        bin="$tmp_root/tape/bin/tape"
    else
        bin="$root/target/debug/tape"
    fi
fi

if [ ! -x "$bin" ]; then
    echo "Tape binary not found or not executable: $bin" >&2
    exit 1
fi

docker build -t tape-ui-e2e "$root/e2e"

cd "$root/e2e"
uv run --locked e2e --check scenarios/*.yaml
uv run --locked ty check
BIN="$bin" TAPE_DOCKER_TEST=1 uv run --locked python -m unittest discover -s tests
uv run --locked e2e-test --binary "$bin"

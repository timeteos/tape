#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
g++ -std=c++20 -Wall -Wextra -O3 simulate.cpp -o "$work/sim"
for scenario in base stress; do
    seq 1 "${SEEDS:-50}" | xargs -P "${JOBS:-12}" -I % sh -c '"$1/sim" "$2" "$3" > "$1/$3-$2.csv"' _ "$work" % "$scenario"
done
python3 report.py "$work"

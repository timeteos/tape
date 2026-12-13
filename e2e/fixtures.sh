#!/bin/sh
# Short test tones with the same searchable labels as the local sample pair.
set -eu
cd "$(dirname "$0")"
mkdir -p artifacts
dir=$(mktemp -d artifacts/fixtures-XXXXXX)
mkdir "$dir/simple_track" "$dir/credits" "$dir/catalog"
tone() {
    ffmpeg -nostdin -loglevel error -f lavfi -i "sine=frequency=$1:duration=2" \
        -metadata title="$2" -metadata artist="$3" -metadata album="$4" "$dir/$5"
}
tone 440 Hyper-Ballad Björk Post simple_track/first.flac
tone 660 Dive 'Pale Blue' Dive simple_track/second.mp3
tone 330 'Woman (feat. Lana Del Rey)' 'Cat Power' Wanderer credits/one.flac
tone 550 'Wanderer / Exit' 'Cat Power' Wanderer credits/two.flac
tone 770 Duet 'Cat Power feat. Guest' Wanderer credits/three.flac
for n in $(seq 1 80); do
    id=$(printf '%03d' "$n")
    tone "$((220+n))" "Track $id" "Artist $id" "Album $id" "catalog/$id.flac"
done
printf '%s\n' "$dir"

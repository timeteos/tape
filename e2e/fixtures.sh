#!/bin/sh
# Generate every sample from a sine wave. No source audio or artwork is read.
set -eu
cd "$(dirname "$0")"
mkdir -p artifacts
dir=$(mktemp -d artifacts/fixtures-XXXXXX)
chmod 755 "$dir"
mkdir "$dir/simple_track" "$dir/credits" "$dir/catalog"
tone() {
    ffmpeg -nostdin -loglevel error -f lavfi -i "sine=frequency=$1:duration=${6:-2}" \
        -metadata title="$2" -metadata artist="$3" -metadata album="$4" \
        -metadata track="${7:-1}" "$dir/$5"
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
# Three albums, two artists, repeated titles and mixed file types.
for album in 1 2 3; do
    artist="Violet Tram"
    if [ "$album" = 3 ]; then artist="Écho Quartz"; fi
    mkdir -p "$dir/volumes/Volume $album"
    for track in $(seq 1 8); do
        ext=flac
        if [ "$((track % 2))" = 0 ]; then ext=mp3; fi
        tone "$((800+album*10+track))" "Signal $track" "$artist" "Volume $album" \
            "volumes/Volume $album/$track.$ext" "$((track+1))" "$track"
    done
done
printf '%s\n' "$dir"

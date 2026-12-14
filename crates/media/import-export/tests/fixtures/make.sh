#!/bin/sh
# Regenerates the audio fixtures of tape-import-export's tests: one second of a
# sine wave per format, without any metadata. Tests add tags to copies of
# them, as a tagger would (ADR 0006). sine.opus is of a format Tape does not
# support: the import refuses it, as it does sine.ogg (any Ogg). Needs ffmpeg
# with libmp3lame, libvorbis and libopus.
set -eu
cd "$(dirname "$0")"

src="-f lavfi -i sine=frequency=440:sample_rate=44100:duration=1"
common="-hide_banner -loglevel error -y -map_metadata -1 -fflags +bitexact -flags:a +bitexact"

ffmpeg $src $common -ac 1 -c:a flac sine.flac
ffmpeg $src $common -ac 1 -c:a libmp3lame -b:a 64k -id3v2_version 0 -write_id3v1 0 sine.mp3
ffmpeg $src $common -ac 1 -c:a aac -b:a 64k sine.m4a
ffmpeg $src $common -ac 1 -c:a aac -b:a 64k -movflags +faststart sine-faststart.m4a
ffmpeg $src $common -ac 1 -c:a alac sine-alac.m4a
ffmpeg $src $common -ac 1 -c:a libvorbis -q:a 0 -page_duration 100000 sine.ogg
ffmpeg $src $common -ac 1 -c:a libopus -b:a 32k -page_duration 100000 sine.opus
ffmpeg $src $common -ac 1 -ar 8000 -c:a pcm_s16le sine.wav

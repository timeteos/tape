#!/usr/bin/env python3
"""Read the tags of a music folder into a TSV in the benchmark's library format.

    python3 experiments/search-eval/scripts/read_tags.py ~/Music my-library.tsv
    cargo run --release --manifest-path experiments/search-eval/Cargo.toml -- --library my-library.tsv

Columns: title artist album album_artist track disc year (with a header).
Reads the music folder only; writes only the output file. Needs `mutagen`
(`pip install mutagen`).
"""

import os
import re
import sys

import mutagen

AUDIO = {".flac", ".mp3", ".m4a", ".aif", ".aiff", ".ogg", ".opus", ".wav"}
HEADER = ["title", "artist", "album", "album_artist", "track", "disc", "year"]


def clean(value):
    return str(value).replace("\t", " ").replace("\r", " ").replace("\n", " ").strip()


def number(value, width):
    """`3/12` -> `3`, `2014-05-01` -> `2014`; empty when there is no number."""
    match = re.match(r"\d+", str(value or "").strip())
    return match.group(0)[:width] if match else ""


def main():
    if len(sys.argv) != 3:
        sys.exit(__doc__)
    root, out = sys.argv[1], sys.argv[2]
    seen = done = failed = 0
    with open(out, "w", encoding="utf-8") as f:
        f.write("\t".join(HEADER) + "\n")
        for folder, _, names in os.walk(root):
            for name in sorted(names):
                if os.path.splitext(name)[1].lower() not in AUDIO:
                    continue
                seen += 1
                path = os.path.join(folder, name)
                try:
                    tags = mutagen.File(path, easy=True)
                except Exception:
                    tags = None
                if tags is None:
                    failed += 1
                    continue

                def get(key, default=""):
                    try:
                        values = tags.get(key)
                    except Exception:
                        values = None
                    return clean(values[0]) if values else default

                row = [
                    get("title", os.path.splitext(name)[0]),
                    get("artist", "Unknown"),
                    get("album"),
                    get("albumartist"),
                    number(get("tracknumber"), 4),
                    number(get("discnumber"), 3),
                    number(get("date"), 4),
                ]
                f.write("\t".join(row) + "\n")
                done += 1
    print(f"{seen} audio files, {done} read, {failed} failed")


if __name__ == "__main__":
    main()

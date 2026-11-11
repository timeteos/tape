#!/usr/bin/env python3
"""Build the benchmark's fixtures from MusicBrainz (core data: CC0).

    python3 experiments/search-eval/scripts/fetch_library.py --cache ~/.cache/tape-search-eval

Writes fixtures/library.tsv and fixtures/absent.tsv next to this folder. Every
response is cached, so that a run can resume and a second one is instant and
gives the same files. Standard library only. Rate limited to one request per
second, as MusicBrainz asks.
"""

import argparse
import hashlib
import json
import os
import sys
import time
import unicodedata
import urllib.error
import urllib.parse
import urllib.request

API = "https://musicbrainz.org/ws/2"
USER_AGENT = "tape-search-eval/0.1 (music player search benchmark)"
MAX_ALBUMS_PER_ARTIST = 12
MAX_TRACKS_PER_ALBUM = 40
ABSENT_TRACKS_PER_ARTIST = 3
HERE = os.path.dirname(os.path.abspath(__file__))
FIXTURES = os.path.join(os.path.dirname(HERE), "fixtures")

last_request = 0.0


def get(path, params, cache):
    query = urllib.parse.urlencode({**params, "fmt": "json"})
    url = f"{API}/{path}?{query}"
    name = hashlib.sha256(url.encode()).hexdigest()
    cached = os.path.join(cache, name + ".json")
    if os.path.exists(cached):
        with open(cached, encoding="utf-8") as f:
            return json.load(f)
    global last_request
    for attempt in range(8):
        wait = last_request + 1.1 - time.time()
        if wait > 0:
            time.sleep(wait)
        last_request = time.time()
        request = urllib.request.Request(url, headers={"User-Agent": USER_AGENT})
        try:
            with urllib.request.urlopen(request, timeout=60) as response:
                data = json.load(response)
            temporary = cached + ".tmp"
            with open(temporary, "w", encoding="utf-8") as f:
                json.dump(data, f)
            os.replace(temporary, cached)
            return data
        except (urllib.error.URLError, TimeoutError, json.JSONDecodeError) as error:
            print(f"  retry {attempt + 1} after: {error}", file=sys.stderr, flush=True)
            time.sleep(2 * (attempt + 1))
    raise RuntimeError(f"giving up on {url}")


def names(path):
    with open(path, encoding="utf-8") as f:
        return [
            line.strip()
            for line in f
            if line.strip() and not line.startswith("#")
        ]


def folded(text):
    text = unicodedata.normalize("NFKD", text)
    return "".join(c for c in text if not unicodedata.combining(c)).casefold()


def same_name(a, b):
    """The same name, whatever the case, accents or kind of hyphen."""
    hyphens = str.maketrans({c: "-" for c in "‐‑‒–—"})
    return folded(a).translate(hyphens) == folded(b).translate(hyphens)


def find_artist(name, cache):
    """The artist with exactly this name or alias, or None: a close name is a
    different artist ("Kanye West Tribute Band")."""
    escaped = name.replace("\\", "\\\\").replace('"', '\\"')
    for query in (f'artist:"{escaped}"', f'alias:"{escaped}"', f'"{escaped}"'):
        candidates = get("artist", {"query": query, "limit": 25}, cache).get("artists", [])
        for artist in candidates:
            if same_name(artist["name"], name):
                return artist
        for artist in candidates:
            for alias in artist.get("aliases", []) or []:
                if same_name(alias.get("name", ""), name):
                    return artist
    return None


def credit(credits):
    return "".join(c["name"] + c.get("joinphrase", "") for c in credits)


def albums_of(artist_id, cache):
    """Official albums, one edition per title, the earliest first."""
    data = get(
        "release",
        {
            "artist": artist_id,
            "status": "official",
            "type": "album",
            "inc": "recordings artist-credits",
            "limit": 100,
        },
        cache,
    )
    by_title = {}
    for release in data.get("releases", []):
        key = folded(release["title"])
        date = release.get("date") or "9999"
        if key not in by_title or date < (by_title[key].get("date") or "9999"):
            by_title[key] = release
    return sorted(by_title.values(), key=lambda r: (r.get("date") or "9999", r["title"]))


def clean(text):
    return " ".join(str(text).split())


def track_rows(release):
    album = clean(release["title"])
    album_artist = clean(credit(release["artist-credit"]))
    year = (release.get("date") or "")[:4]
    rows = []
    for disc, medium in enumerate(release.get("media", []), start=1):
        for track in medium.get("tracks", []):
            if len(rows) >= MAX_TRACKS_PER_ALBUM:
                return rows
            credits = track.get("artist-credit") or release["artist-credit"]
            # MusicBrainz's placeholders ([silence], [untitled]) name nothing.
            if clean(track["title"]).startswith("["):
                continue
            rows.append(
                [
                    clean(track["title"]),
                    clean(credit(credits)),
                    album,
                    album_artist,
                    str(track.get("position", "")),
                    str(disc),
                    year,
                ]
            )
    return rows


def write_tsv(path, header, rows):
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "w", encoding="utf-8") as f:
        f.write("\t".join(header) + "\n")
        for row in rows:
            f.write("\t".join(row) + "\n")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--cache", required=True, help="folder for the cached responses")
    parser.add_argument("--tracks", type=int, default=10_000, help="how many tracks to keep")
    args = parser.parse_args()
    cache = os.path.expanduser(args.cache)
    os.makedirs(cache, exist_ok=True)

    albums_by_artist = []
    for name in names(os.path.join(HERE, "artists.txt")):
        artist = find_artist(name, cache)
        if artist is None:
            print(f"NOT FOUND: {name}", flush=True)
            continue
        if not same_name(artist["name"], name):
            print(f"note: {name!r} is an alias of {artist['name']!r}", flush=True)
        albums = [track_rows(r) for r in albums_of(artist["id"], cache)]
        albums = [album for album in albums if album]
        count = sum(len(album) for album in albums)
        print(f"{artist['name']}: {len(albums)} albums, {count} tracks", flush=True)
        albums_by_artist.append((artist["name"], albums))

    # One album at a time from each artist in turn, until there are enough, so
    # that no prolific artist crowds out the others. Deterministic.
    rows = []
    seen = set()
    position = 0
    while len(rows) < args.tracks and position < MAX_ALBUMS_PER_ARTIST:
        added = False
        for _, albums in albums_by_artist:
            if position < len(albums) and len(rows) < args.tracks:
                for row in albums[position]:
                    key = (row[0], row[1], row[2], row[4], row[5])
                    if key not in seen:
                        seen.add(key)
                        rows.append(row)
                        added = True
        if not added:
            break
        position += 1
    rows = rows[: args.tracks]
    rows.sort(key=lambda r: (folded(r[3]), r[6], folded(r[2]), int(r[5] or 0), int(r[4] or 0) if r[4].isdigit() else 0))
    header = ["title", "artist", "album", "album_artist", "track", "disc", "year"]
    write_tsv(os.path.join(FIXTURES, "library.tsv"), header, rows)
    print(f"library: {len(rows)} tracks, {len({r[3] for r in rows})} album artists, "
          f"{len({(r[2], r[3]) for r in rows})} albums", flush=True)

    # Names of artists that are not in the library, and some of their tracks.
    present = {folded(r[1]) for r in rows} | {folded(r[3]) for r in rows}
    titles = {folded(r[0]) for r in rows}
    absent = []
    for name in names(os.path.join(HERE, "absent.txt")):
        artist = find_artist(name, cache)
        if artist is None or folded(artist["name"]) in present:
            continue
        absent.append(["artist", artist["name"]])
        albums = [track_rows(r) for r in albums_of(artist["id"], cache)]
        picked = 0
        for row in (row for album in albums for row in album):
            if picked == ABSENT_TRACKS_PER_ARTIST:
                break
            if folded(row[0]) not in titles and len(row[0]) >= 8:
                absent.append(["track", row[0]])
                titles.add(folded(row[0]))
                picked += 1
    write_tsv(os.path.join(FIXTURES, "absent.tsv"), ["kind", "name"], absent)
    print(f"absent: {len(absent)} names", flush=True)


if __name__ == "__main__":
    main()

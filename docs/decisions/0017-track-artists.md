# 0017. The artists of a track

- Status: Accepted; implemented
- Date: 2026-12-12

## Context

A track often has several artists: featurings ("Disiz & Theodora", "Burial,
Four Tet & Thom Yorke"), and classical recordings that name the soloist, the
orchestra and the conductor. With one artist text per track, each such
combination becomes an artist of its own: "Disiz & Theodora" has a page, a
photo and a place in the artist list, while Disiz's page misses the track.

MusicBrainz models this as an *artist credit*: an ordered list of artists, each
with the name it is credited under and a join phrase (" & ", " feat. "), the
displayed text being their concatenation. Picard writes it to files as `ARTIST`
(the joined text) and `ARTISTS` (one value per artist).

Tape keeps one `tracks` table from which albums and artists are computed, with
names as ids ([0001](0001-operation-log-and-replication.md), section 3). A
table relating tracks to artists would end that.

## Decision

### The field

A track's artists are one replicated field, `Artists`: an ordered list of at
most `MAX_TRACK_ARTISTS` = 8 entries, each a name and an optional explicit sort
name.

```rust
pub struct TrackArtist { pub name: String, pub sort_name: Option<String> }
pub struct TrackArtists(Vec<TrackArtist>); // 0 to 8 entries
```

- A name is not empty or whitespace-only, and appears once in the list. A sort
  name follows the rule of the other optional texts ([0001](0001-operation-log-and-replication.md), `SetTrackField`).
- An empty list is the unknown artist.
- The whole list is one last-writer-wins value with one version (`artists_v`):
  `RegisterTrack` carries it, `SetTrackField` replaces it. Its names and sort
  names together are at most `2 × MAX_TEXT_BYTES`, the budget of the artist
  and artist sort name fields it replaces, so the compile-time bound on
  operation sizes holds.
- The album artist stays one name with one optional sort name: an album is the
  work of one artist.

No display text is stored. It is built in Rust from the list, by one method of
`TrackArtists`: names joined with ", ", the last two with " & " ("Burial, Four
Tet & Thom Yorke"); "Unknown artist" for an empty list.

### Projection

`tracks` holds the list in fixed slots, n from 1 to 8, written by the
projection with the field:

| Column | Holds |
|---|---|
| `artist_n` | the n-th name, `NULL` past the list's end |
| `artist_id_n` | its browsing id, `'artist:' \|\| name`; `artist_id_1` is `unknown-artist` for an empty list |
| `artist_sort_name_n` | the explicit sort name |
| `artist_sort_n` | the sort key: the explicit sort name, else the automatic one (lower case, one leading article removed) |

Each `artist_id_n` has an index. The album credit, the album artist or else
the first artist, gives the album's id (`COALESCE(album_artist, artist_1) NUL
album`) and the key track lists sort by.

```mermaid
flowchart LR
  F["Artists field<br/>[Burial, Four Tet, Thom Yorke]"] --> P[projection]
  P --> S["tracks.artist_1..8<br/>artist_id_1..8, sort keys"]
  S --> A["artists view<br/>UNION of the 8 slots + album_artist"]
  S --> L["album id and list sort<br/>album artist, else artist_1"]
  S --> Q["artist filter<br/>artist_id_1 = ? OR … OR artist_id_8 = ?"]
```

- The `artists` materialized view is a `UNION` of the eight slots and the album
  artist. "Burial, Four Tet & Thom Yorke" gives three artists, never a fourth.
  An artist's sort key prefers an explicit one, the smallest among several.
- `artist_files` counts, per artist, the tracks that name it in any slot: a
  track with two artists counts for both.
- An artist filter (an artist page, playing an artist, its files) is written as
  `artist_id_1 = ? OR … OR artist_id_8 = ?`, which Turso runs as one index
  search per slot. `? IN (artist_id_1, …, artist_id_8)` scans the table: on a
  million tracks it took 186 ms against 0.46 ms (Turso 0.9.0-pre.8, measured
  2026-12-12).
- Search indexes each artist once, and a track under all its artists' names.

### Where artists are shown

- Track lists sort by the album credit (album artist, else the first artist),
  the name the album is grouped under, and show it first, followed by the
  track's other artists joined as in the player: "A", "A, B & C" when the
  credit is among the track's artists, "Various Artists · B" when it is not.
  The text then starts with the name the list is sorted by.
- Album and artist pages show the track's artists as the player does ("B, A &
  C"), and nothing when the credit is the only artist.
- The player and the search results for tracks show the joined text.
- An artist's page lists the tracks that name it in any slot, grouped by album:
  the albums it appears on.

### Renaming an artist

Renaming artist A to B rewrites every track whose list holds A (keeping that
entry's sort name) and every album artist equal to A, as one `SetTrackField`
per changed field and track.

### Files

Import reads, in order:

1. a multi-valued `ARTISTS` (lofty's `TrackArtists`), with the sort names of a
   multi-valued `ARTISTSSORT` at the same positions;
2. several `ARTIST` values;
3. one `ARTIST` text, split where it says " feat. ", " ft. " or " featuring "
   (any case). No other separator is split: "Simon & Garfunkel" and "Earth,
   Wind & Fire" are one artist each. Library care proposes the other splits,
   only when a part already exists as an artist
   ([0011](0011-metadata-and-library-care.md)).

With one artist, `ARTISTSORT` is its sort name. Names past the eighth, or
past the list's size limit, are dropped and logged. Sort names pair with
names by position before blank names are dropped. With no artist tag but an
album artist, the album artist is the track's single artist: otherwise the
track would not appear on that artist's page.

Export writes `ARTIST` (the joined text), `ARTISTS` for any one artist or
more (so that one artist named "A feat. B" is not split again) and, when an
artist has an explicit sort name, `ARTISTSSORT` (one value per artist, a
space for those without: lofty drops empty Vorbis values, which would shift
the others); `ARTISTSORT` too when there is one artist with a sort
name.

## Alternatives considered

- **A `track_artists` table** (track, position, name). The relational form, and
  MusicBrainz's. Every artist read, view and filter becomes a join, and the
  single table that albums and artists are computed from is gone.
- **Turso arrays (`TEXT[]`)**: they require `STRICT` tables, and Turso documents
  no index on an element and no way to expand one in a view, which the artist
  filter and the `artists` view need.
- **Keeping the joined text** next to the list, as the `ARTIST` tag does: it
  preserves phrasing like "feat.", but it is a second value that can disagree
  with the list, and a rename would have to edit inside it.
- **Join phrases** (MusicBrainz's form): they only serve to rebuild a stored
  text, which Tape does not keep.
- **Splitting on "&", "," or "/" at import**: wrong for many real names
  ("Simon & Garfunkel", "Tyler, The Creator", "AC/DC").

## Consequences

- A ninth artist is lost on import.
- A track with several artists counts once per artist in artist totals, so they
  add up to more than the library.
- Changing a sort name replaces the whole list: concurrent edits of two
  artists of one track keep only the later one.
- Libraries made before this decision are recreated (export, then import:
  [0006](0006-importing-files.md)).

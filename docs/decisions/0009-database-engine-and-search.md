# 0009. Database engine and search: Turso, materialized views, trigram full-text search

- Status: Accepted, implemented in `tape-catalog`; the desktop search palette
  (artists, albums and tracks sections) uses `Catalog::search`
- Date: 2026-11-09

## Context

Every database of the app (each library's catalog, and the device database of
[ADR 0003](0003-device-storage.md)) used `libsql` 0.10. Three things were
missing from it:

- **Albums and artists are computed from tracks** ([ADR 0001](0001-operation-log-and-replication.md),
  section 3). As plain views they are computed again at every read; as
  tables, the projection would have to create and delete an album row as its
  last track comes and goes, whatever order operations arrive in, which is the
  kind of bookkeeping the projection rules avoid.
- **Search was a substring test** (`lower(title) LIKE '%text%'` on title,
  artist, album). It finds no accented name typed without accents (`bjork`),
  no punctuated name typed without punctuation (`acdc`), nothing with a typo,
  and nothing when artist and title words are mixed (`creep radiohead`).
- **Reads shared the writer's connection.** A read could see a write
  transaction that was not committed yet, and the device database had no
  write lock at all: a write could land inside another task's transaction and
  be lost when that one rolled back.

Turso (the Rust rewrite of SQLite) has materialized views, full-text search,
and concurrent writes. Its full-text search is
[Tantivy](https://github.com/quickwit-oss/tantivy) behind SQL, with a fixed list of tokenizers.

Search quality was measured, not guessed: `experiments/search-eval` is a benchmark
that draws tracks, albums and artists at random from a library, generates what
someone would type for each (the exact name, first letters, no accents, a
typo, artist and title words mixed...), runs every candidate method, and scores
the first 5 results of each section, with failures weighted by how bad they are
(missing an exact name costs ten times a missed typo). Its reports, 20 draws
each, are [on a 10,000-track library built from MusicBrainz](../../experiments/search-eval/results/library/report.md)
and [on a personal library of 686 tracks](../../experiments/search-eval/results/music/report.md).

## Decision

### Engine

Every database uses Turso, pinned exactly (`turso = "=0.9.0-pre.2"`): the
catalog's SQL (materialized views, the full-text index) is written for this
version, and 0.8.3 computed materialized views wrongly (a `MIN` became `NULL`
after a delete) and failed to commit large transactions with a view.

The durable tables and their ordinary indexes are declared as Toasty models
in the catalog, device storage and tracklist `schema.rs` modules. Tape's
`tape-db` adapter runs Toasty 0.11 against the pinned Turso engine. The
catalog schema module also declares the disposable download cache, views,
full-text index, partial index, collated indexes and check constraints. The device database and
tracklist use SQLite's `user_version`; the catalog keeps its schema version
in `schema_meta`.

Toasty handles device configuration, most file-storage queries, catalog
metadata, and tracklist state and source batches. Replication batch reads lease
a catalog reader independently of the model connection.
The catalog's projection, grouped reads and search use native Turso SQL,
as do the tracklist's set-based ordering operations. File-storage conditional
writes that need an affected-row count or a conditional upsert run as a
single SQL statement through Toasty.

Two experimental flags are on: materialized views and index methods (the
full-text index). Concurrent writes (MVCC) stay off: Turso refuses
materialized views in that mode, and the catalog's writes are serialized by
the lock that numbers operations anyway.

A Turso connection runs one statement at a time; two tasks using it at once
get an error, reads included. So:

- **Catalog**: one connection for writes, used under the lock that numbers the
  operations; reads lease a connection from a small pool for as long as they
  read their rows. Turso uses WAL, so a reader sees what is committed, never a
  write in progress.
- **Device database**: its one connection, shared by the config store and the
  device storage, is leased through a one-connection Toasty pool. The file
  lookup for catalog windows binds 32-byte blob IDs directly, avoiding hex
  formatting and parsing in that path.

### Albums and artists: materialized views

`albums` and `artists` are materialized views over `tracks`: the database
updates them as rows of `tracks` change, so nothing writes them and they cost
nothing to read.

```mermaid
flowchart LR
    log[operations] -- "projection.rs" --> tracks
    tracks -- "kept by the database" --> albums[albums<br/>materialized view]
    tracks -- "kept by the database" --> artists[artists<br/>materialized view]
    tracks -- "written with each row" --> index[tracks_search<br/>full-text index]
```

What Turso requires of them shaped the schema:

- **No generated columns under a view.** `tracks.artist_id`,
  `tracks.album_id` and the optional `tracks.album_artist_id` are plain indexed
  columns computed by the same statement that inserts or edits metadata.
  Every track has an album browsing identity. Named groups use `'artist:' ||
  artist` and `COALESCE(album_artist, artist) || char(0) || album`; the NUL
  separates names without escaping. Blank names (space, tab, LF and CR) use
  reserved unknown identities, with hex-encoded names keeping virtual album
  IDs separate from real album IDs. `projection` owns these expressions;
  reads, search, file counts and artwork use indexed keys directly.
  Raw optional album metadata remains optional. Unknown labels are supplied
  when presenting groups, not written into track metadata. Materialized
  views group by the stored identities, without read-time fallback unions.
  Schema version 19 requires recreating libraries; there is no legacy support.
- **Every column grouped or aggregated, no subquery, no `ORDER BY`.** An
  album's cover ("the cover of its first track, by disc then number, that has
  one") was a correlated subquery; on Turso it made `SELECT * FROM albums`
  take 15 s at 5,000 tracks. It left the view: the catalog looks the covers up
  for the albums a read returns, in one query.
- **A view cannot be indexed**, full-text index included. Albums and artists
  are found through the tracks (below).

An album's track count and total length are in the view, so an unfiltered
album grid reads the view alone.

### Search: trigrams in the full-text index of `tracks`

```mermaid
flowchart TD
    q["query: 'Bjork tet'"] --> fold["fold: 'bjork', 'tet'"]
    fold --> grams["trigrams, padded at the start of each word:<br/>'  b' ' bj' 'bjo' 'jor' 'ork' '  t' ' te' 'tet'"]
    grams --> fts["fts_match / fts_score on tracks_search<br/>(grams ORed, BM25, title weighs 2)"]
    fts --> cut["three queries, read best first, those scoring<br/>at least half of the section's best"]
    cut --> sections["tracks: the hits<br/>albums, artists: the first hit naming each"]
    sections --> palette["at most 64 of each, for the search palette"]
```

- **What is indexed.** Four columns of `tracks` hold the title, artist, album
  and album artist (or artist when there is none) *folded*: accents removed
  (`é → e`, also `ø → o`, `ł → l`, `ß → ss`, `æ → ae`), apostrophes dropped
  (`don't → dont`), lower case, split into words on anything else, each word
  padded as `"  word "`. The projection writes them with the names. The index
  uses Turso's `ngram` tokenizer with 3-letter grams; the padding makes the
  grams `"  f"` and `" fo"` mark the start of a word.
- **A query** is folded the same way and becomes the trigrams of its words,
  ORed. An item sharing one trigram matches; BM25 ranks the items sharing
  many, and rare, trigrams first.
- **Sections.** The search is the palette: `Catalog::search` runs three
  queries together, each `SELECT <fields>, fts_score(...) ... WHERE
  fts_match(...) ORDER BY score DESC`, with nothing else in the `WHERE`, the
  score alone in the `ORDER BY`, and no `DISTINCT` or `GROUP BY` (the index
  does not order the hits otherwise, and every match is sorted). The tracks
  query ends with `LIMIT 64`; the albums and artists queries cannot (several
  rows name the same album or artist), so the index scores all their
  matches. The
  columns and boosts of a section are in the query text. Tracks match in all
  four columns. Albums match in the album (boost 2) and the credit (1), and
  artists in the artist column alone, so an artist who is only an album
  artist is not listed. Rows are read best first, an album or artist kept the
  first time it appears, up to 64 of each, stopping below half of the
  section's best score. No listing is filtered by text.
- **Covers.** A track shows its own cover, none if it has none. An album
  shows the cover of the first row found for it, which may be none.
- **Writing.** Every write keeps the index up to date, which costs a few
  milliseconds per track written. A rebuild from the log drops the index
  during the replay and builds it once.

## Alternatives considered

### Search methods

Scores out of 100 from the benchmark (20 draws each); the full tables are in
the reports linked above.

| Method | 10,000 tracks | 686 tracks | Search, 10,000 tracks (mean / worst) |
|---|---|---|---|
| Word prefixes, typo correction when nothing matches, in memory | **86.2** | **95.3** | 1.1 / 26 ms |
| Trigrams in memory | 84.3 | 93.0 | 1.3 / 5 ms |
| **Trigrams in Turso's full-text index of `tracks` (chosen)** | 80.4 | 93.2 | 4.1 / 15 ms |
| The same with three indexes (tracks, albums, artists tables) | 81.7 | 93.3 | 1.4 / 7 ms |
| Word prefixes, no typo correction (in memory, or stored prefixes in Turso) | 69.2 | 76.6 | |
| Turso full-text, default tokenizer (whole words) | 60.2 | 64.8 | |
| `nucleo`, the fuzzy matcher of the Hummingbird player | 66.8 | 77.4 | 1.7 ms |
| `LIKE '%text%'` (what the app did) | 48.3 | 58.1 | 0.4 ms |

- **Word prefixes with typo correction, in memory**, scores best. It is about
  500 lines of matching and ranking to maintain, plus a vocabulary kept in
  memory and updated with every write. The trigram index is a database feature
  configured in one statement: simpler is preferred over 2 to 6 points.
- **Trigrams in memory** scores a little higher on the large library, for the
  same reason the database version loses (below), but keeps an index in
  memory beside the database.
- **Three indexes on real `albums` and `artists` tables** scores 1 point more
  on the large library, but needs those tables, written by the projection:
  what the materialized views avoid.
- **Turso's whole-word search** cannot find a word being typed: its prefix
  queries (`tet*`) are documented but do not work in this version. Storing
  every prefix of every word works (`four` stored as `f fo fou four`) but
  corrects no typo, and was the slowest to write.
- **`nucleo`** (fuzzy subsequences) fails names typed in capitals (a capital
  makes it case-sensitive) and most typos, and returns many unrelated items.

### What the chosen method gives up

From the per-query tables of the reports (10,000 tracks):

- **It almost never finds nothing.** Any item sharing one trigram matches, so
  a name that is not in the library still shows something (0% of such
  searches show nothing, against 74% for the best method). Showing nothing or
  something unrelated is about the same to the user.
- **Half-typed names on a large library**: the first 8 letters find the item
  first in its section 67% of the time, against 83% for the best method; on the
  686-track library, 95% against 97%.
- **Exact names**: 98% found first, against 100% (100% on the small library).

It is better at two typos in a word (94% against 87%) and at letters from the
middle of a word (40% against 15%).

### Engine

- **Stay on `libsql`**: SQLite's FTS5 could run the same trigram search (it
  has a trigram tokenizer and can remove diacritics), in a virtual table kept
  in sync with `tracks` by triggers. But there are no materialized views, so
  albums and artists stay computed at every read, or become tables the
  projection maintains. Turso gives both, and the move was also the moment to
  separate reads from writes.
- **Turso 0.8.3**: wrong results in materialized views, failed commits of
  large transactions with a view; fixed in 0.9.0-pre.2.
- **Concurrent writes (MVCC)**: incompatible with materialized views, and
  little use with writes already serialized by the operation lock.

## Consequences

- **No upgrade path.** A catalog or device database of another schema
  version is refused when opened, and the app's data directory is deleted by
  hand: the app has no users to stay compatible with.

- **A pre-release dependency**, pinned exactly. Upgrading Turso means running
  the catalog's tests (the model test replays random histories and compares
  the materialized views with what the model shows) and the timing test
  (`crates/data/catalog/tests/performance.rs`, ignored by default).
- **Folding is the app's job.** No Turso tokenizer removes accents, and none
  can be added. If Turso adds a folding option ([turso#8911](https://github.com/tursodatabase/turso/issues/8911),
  where this use case is described), the four `search_*` columns can index
  the names directly.
- **Ranking is relative.** The 50% cut compares scores within one section, and
  BM25 weighs a trigram by its rarity in the library, so the same query can
  keep more or fewer tracks as the library grows; in a tiny library a short
  query can drop a track it should keep.
- **Tracks sort by their own year, and no track list joins the albums
  view.** A join with the materialized view stops the query from reading
  tracks in index order, so a track list reads `tracks` alone. The default
  sort (artist, year, album, disc, track number) has an index with exactly
  those columns, so it reads one page and stops; so do the sorts by title and
  by artist alone. A sort that starts with another key (album, year,
  duration, track number) reads and orders every track. Albums still sort by
  their year, the earliest of their tracks'.
- **Timings at 50,000 tracks** (release build): a page of tracks sorted by
  default, title or artist under 2 ms; sorted first by album, year, duration
  or track number 32 to 43 ms; a page of albums 3 ms, the artists 0.3 ms, a
  search 5 ms, adding an album of 12 tracks 42 ms (the index is live),
  registering all 50,000 tracks 390 s (8 ms a track), rebuilding the
  projection from the log 19 s. Reading every track's files (`files(all)`)
  takes 163 ms.
- **Search across sections is `Catalog::search`.** It returns the artists,
  albums and tracks sections, ranked, from the one full-text index, as the
  benchmark measured it (`turso-trigram-cut50-one-index`, the variant chosen
  here). The desktop palette lists 5 of each and expands a section on request;
  the mobile Search tab does the same through the bridge's `search` command
  and the snapshot's `search` answer.

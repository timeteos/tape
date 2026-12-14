# 0009. Database engine and search: Turso, materialized views, trigram full-text search

- Status: Accepted, implemented in `tape-catalog`; the desktop search palette
  and mobile Search tab use `Catalog::search` for one merged score-ordered list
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

[ADR 0014](0014-toasty-orm.md) defines how Tape uses Toasty with
Turso and how to evaluate upgrades. The device database and tracklist use
SQLite's `user_version`. The catalog keeps its schema version in `schema_meta`.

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
    tracks -- "projection.rs" --> entries[search_entries]
    tracks -- "kept by the database" --> albums[albums<br/>materialized view]
    tracks -- "kept by the database" --> artists[artists<br/>materialized view]
    entries -- "written with each row" --> index[search_entries_fts<br/>full-text index]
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
  Schema version 0 requires recreating development libraries; there is no legacy support.
- **Every column grouped or aggregated, no subquery, no `ORDER BY`.** An
  album's cover ("the cover of its first track, by disc then number, that has
  one") was a correlated subquery; on Turso it made `SELECT * FROM albums`
  take 15 s at 5,000 tracks. It left the view: the catalog looks the covers up
  for the albums a read returns, in one query.
- **A view cannot be indexed**, full-text index included. Albums and artists
  are found through the tracks (below).

An album's track count and total length are in the view, so an unfiltered
album grid reads the view alone.

### Search: trigrams in a unified `search_entries` index

```mermaid
flowchart TD
    q["query: 'Bjork tet'"] --> fold["fold: 'bjork', 'tet'"]
    fold --> grams["trigrams, padded at the start of each word:<br/>'  b' ' bj' 'bjo' 'jor' 'ork' '  t' ' te' 'tet'"]
    grams --> fts["single fts_match / fts_score on search_entries_fts<br/>(grams ORed, BM25, LIMIT N)"]
    fts --> cut["keep hits scoring at least half of the best"]
    cut --> hydrate["load track, album (with cover) and artist details"]
    hydrate --> palette["at most 64 merged hits, ranked best first"]
```

- **What is indexed.** Because Turso refuses indexes on materialized views
  (`views may not be indexed`), `projection` maintains a small `search_entries`
  table holding one row per searchable artist, album and track (`key`, `kind`,
  `entity_id`, `search_text`). Each entity's names are *folded*: accents removed
  (`é → e`, also `ø → o`, `ł → l`, `ß → ss`, `æ → ae`), apostrophes dropped
  (`don't → dont`), lower case, split into words on anything else, each word
  padded as `"  word "`. An artist holds its name; an album holds its title and
  credit; a track holds its title, artist, album and distinct album artist.
  The index (`search_entries_fts`) uses Turso's `ngram` tokenizer with 3-letter
  grams; the padding makes `"  f"` and `" fo"` mark the start of a word.
- **A query** is folded the same way and becomes the trigrams of its words,
  ORed. An item sharing one trigram matches; BM25 ranks the items sharing
  many, and rare, trigrams first.
- **Unified ranking.** `Catalog::search` runs one query:
  `SELECT kind, entity_id, fts_score(search_text, ?1) AS score FROM
  search_entries WHERE fts_match(search_text, ?1) ORDER BY score DESC LIMIT N`,
  with nothing else in the `WHERE` and the score alone in the `ORDER BY`.
  Because artists, albums and tracks are separate documents in one `search_text`
  column, they share a single BM25 IDF and score space, and length
  normalization naturally ranks shorter exact matches above longer ones
  (artist above its albums and tracks on an artist query; album above its
  tracks on an album query). Hits scoring below half of the best are dropped,
  and details for the surviving IDs are loaded in order. No listing is filtered
  by text.
- **Covers.** A track shows its own cover, none if it has none. An album shows
  its album cover (`Catalog::album_covers`).
- **Writing.** Every write keeps `search_entries` and `search_entries_fts` up
  to date (`ON CONFLICT DO NOTHING` avoids rewriting an existing artist or
  album row for every track in an album; edits and deletes prune an album or
  artist only when its last track leaves). Rebuild and first sync replay with
  the browsing indexes, materialized views and full-text index out of the
  write path. They compute album years and search entries from the final
  projection and build the derived structures once. The first sync commits
  log pages as it receives them and activates the library after finalization.
  A catalog reopened after an interruption finalizes its committed pages
  before exposing them. Pages commit with `synchronous = NORMAL`: a crash may
  lose the last ones, which the next sync pulls again. The finalizing commit
  runs with `FULL`.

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

- **A pre-release dependency**, pinned exactly. Follow
  [ADR 0014](0014-toasty-orm.md) when evaluating a new Turso version.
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
- **Search is `Catalog::search`.** It returns artists, albums and tracks merged
  into one score-ordered list (up to 64 items) from `search_entries_fts`. Both
  the desktop palette and the mobile Search tab render that single ordered list.

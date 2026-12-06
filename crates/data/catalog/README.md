# tape-catalog

One library on this device: its operation log, and the SQL tables projected
from it. See [ADR 0001](../../../docs/decisions/0001-operation-log-and-replication.md)
(the operations and what they do to the tables).

## What it does

- **Writes** user actions as operations of this device (`write`, and helpers
  such as `register_tracks`, `create_tag`, `add_tag_to_tracks`,
  `set_track_field`, `delete_track`, `delete_tracks`), applied in one transaction. The
  `Author` that numbers them is restored from the log when the catalog opens.
- **Appends** operations received from peers (`append`), each causally
  ready, and serves its own (`clock`, `missing_from`) — what the replication
  protocol's `OpLog` needs; the app provides the adapter.
- **Projects** every operation into the tables with the merge rules of the
  spec, in `src/projection.rs` and nowhere else (tag display names
  included). Albums and artists are views: nothing writes them.
- **Reads** for views: `tracks`, `track_view_rows`, `count_tracks`,
  `album_groups`, `count_album_groups`, `albums`, `artists`, `count_artists`,
  `tags`. The listings read by `LIMIT`/`OFFSET`; `track_rail`,
  `album_rail` and `artist_rail` give the first sort key's value at every
  `step`th row of a listing, numbered by `row_number()` over the listing's own
  `ORDER BY` (ADR 0012).
- **Streams ordered IDs** through `track_id_rows`, keeping one pooled connection and
  one query result open until the cursor is dropped. Playback uses it to freeze sources
  without collecting every ID in RAM.
- **Rebuilds** the tables from the log (`rebuild`).
- **Listening statistics** (`listening_stats`): SQL aggregates over `plays` for
  a half-open timestamp range, with a fixed local UTC offset and day/month buckets.
  Includes library size, earliest play, tops, hourly cells and named devices.

It does not know where files are: `files(filter)` says which blobs a scope
needs (`covers()`: every cover of the library, each once), and the device storage (`tape-storage`, [ADR 0003](../../../docs/decisions/0003-device-storage.md))
says which of them this device has. What it knows is what this device
reported (`availability`) and, for the open library, what it is downloading
(`downloading`, kept by the app: `set_downloading`, `mark_downloading`);
from them it counts a collection's files in one query (`CollectionFiles`:
`collection_files`, `album_files`, `artist_files`, `tag_files`), and what a
download or a removal would involve (`to_download`, `last_copies`), and which audio
blobs, each once with its size, a download would fetch (`audio_to_download`).

## Tables

[src/schema.rs](src/schema.rs) declares the Toasty table models and the Turso views and indexes.

| Table | Role |
|-------|------|
| `operations` | the log, in local appending order (a causal order); each operation in the binary encoding of `tape_core::ops::wire` |
| `observed` | each author's latest `Observed` clock, needed by untags |
| `library_info` | the library's id and name |
| `tracks`, `tags` | current values, each editable field with its version (`*_v`, 16 bytes, compared as bytes); a deleted track or tag has no row; `tracks.availability` (`local` or `remote`, not replicated) says whether this device reported having the track's file; `tracks.listens` projects the track's total listen count from `RecordPlay` operations (indexed by `idx_tracks_listens`) |
| `artist_images` | last-writer-wins default portrait (`image_*`) and optional header banner (`banner_*`) blobs per derived `artist_id` |
| `track_tag_associations` | per (track, tag, device), that device's latest addition; `track_tags` is a view over it |
| `track_tag_positions` | last-writer-wins position per (tag, track), retained while untagged; indexed by (tag, position, track) |
| `devices` | every membership ever added: device id, key, name; `removed` ones never come back (the device may be paired again under a new id); `local` marks this copy's own |
| `discovery_secret` | creation credential for discovery and sync; lowest-version initialization wins, including a forged earlier initialization by a hostile member (ADR 0001) |
| `remote_storage` | per (blob, device), a device that reported having the audio file (`AcquiredFile`); rows of removed devices stay, readers ignore them |
| `downloading` | the blobs this device is downloading: a cache of the device storage, not the log's; filled by the app when the library opens, kept while it is open, left alone by a rebuild (ADR 0005) |
| `search_history` | the last clicked search items on this device (`kind`, `entity_id`, `used_at_ms`), not in the log and left alone by a rebuild |
| `albums`, `artists` | materialized views over `tracks`, kept by the database as tracks change; `tracks.album_id` and `tracks.artist_id` are plain columns, computed by SQL with the names they derive from. An album's cover is not in the view: it is looked up for the albums a read returns |
| `search_entries`, `search_entries_fts` | one row per searchable artist, album and track holding its folded, padded names in `search_text`, indexed by a single trigram full-text index (`src/search.rs`) |

## Engine

The database is Turso (`turso`, pinned exactly: a pre-release). Writes go through one connection,
under the lock that numbers the operations. Reads go through a small pool of connections, which see
what is committed, never a write in progress. A connection serves one task at a time (two at once
fail), which is why reads lease their connection for as long as they read their rows.

`Catalog::search` runs one full-text query against `search_entries_fts`, read best first up to the
limit the caller gives (the app asks 64), stopping below half of the best score, and then loads the
matched tracks, albums (with their covers) and artists in order. Artists, albums and tracks share
one BM25 score space in `search_entries.search_text`, so a single ranked list is returned. No
listing is filtered by text.

Every write keeps the index up to date, which costs a few milliseconds per track written. A rebuild
drops it during the replay and builds it once.

Browsing identities are plain indexed columns written atomically with metadata
by `projection`: `artist_id`, `album_id` (always present) and the optional
`album_artist_id` for an explicit album credit. Named albums use
`COALESCE(album_artist, artist) || char(0) || album`, named artists
`'artist:' || artist`. Missing names share reserved `unknown-artist`,
`unknown-album:` and `unknown-artist-album:` identities (`src/grouping.rs`).
Blank means space, tab, LF or CR only. Literal names such as `Unknown artist`
remain distinct. Raw metadata is never replaced with these labels.

`albums` and `artists` materialize groups directly from those columns. Readers,
search results, playback filters, file totals and artwork lookups use the stored
identities; queries do not reconstruct keys or union in missing-name groups.
Album IDs are required throughout the catalog API. Group views supply missing-name
display labels; the raw track metadata stays unchanged.
Catalogs on schema 29, 30, or 31 are upgraded in place to schema 32 when opened (creating or extending `artist_images` and its indexes, adding and backfilling `tracks.listens` from `plays`, and creating `idx_tracks_listens`); older schemas still require recreating libraries.

## Tests

- `tests/model.rs`: random histories (`tape_catalog_model::random`), each
  device's log appended to a fresh catalog; the catalog must show what the
  model shows, and `rebuild` must leave every projected table unchanged.
  `CATALOG_SEED=<n>` replays one seed.
- `tests/catalog.rs`: the API (writing and reading, reopening, two catalogs
  syncing, refusals, paging).
- `tests/performance.rs`: timings at the size of a large library; ignored by
  default (`--ignored`).

`edit_tracks` compares loaded field values while holding the author lock (also
used by replication), then writes only changed fields in one transaction. Any
conflict rejects the complete patch. It uses existing replicated field operations;
no projection rule changes are involved.
Optional `artist_sort_name` and `album_artist_sort_name` are replicated editable fields,
read from and written to audio sort tags. Explicit names sort trimmed and lower-case,
without removing articles. Clearing an override restores the automatic name-based
key (lower-case without one leading article). Renaming an artist preserves its override.
The derived keys drive track, album and artist browsing. Schema changes require
recreating development libraries.
`add_tag_to_tracks` appends newly tagged tracks under the author lock.
`move_tracks_in_tag` moves an ordered batch just before or just after a track
(`Placement`), splitting equal-position runs when needed. `TrackSort::TagOrder` requires one
`HasTag` filter, alone or within `And`, and orders by position then track id.

# tape-catalog

One library on this device: its operation log, and the SQL tables projected
from it. See [ADR 0001](../../../docs/decisions/0001-operation-log-and-replication.md)
(the operations and what they do to the tables).

## What it does

- **Writes** user actions as operations of this device (`write`, and helpers
  such as `register_tracks`, `create_tag`, `add_tag_to_tracks`,
  `set_track_field`, `delete_track`), applied in one transaction. The
  `Author` that numbers them is restored from the log when the catalog opens.
- **Appends** operations received from peers (`append`), each causally
  ready, and serves its own (`clock`, `missing_from`) — what the replication
  protocol's `OpLog` needs; the app provides the adapter.
- **Projects** every operation into the tables with the merge rules of the
  spec, in `src/projection.rs` and nowhere else (tag display names
  included). Albums and artists are views: nothing writes them.
- **Reads** for views: `tracks`, `track_view_rows`, `count_tracks`,
  `album_groups`, `albums`, `artists`, `tags`, `tag_usage`.
- **Rebuilds** the tables from the log (`rebuild`).

It does not know where files are: `files(filter)` says which blobs a scope
needs, and the device storage (`tape-storage`, [ADR 0003](../../../docs/decisions/0003-device-storage.md))
says which of them this device has.

## Tables

| Table | Role |
|-------|------|
| `operations` | the log, in local appending order (a causal order); each operation in the binary encoding of `tape_core::ops::wire` |
| `observed` | each author's latest `Observed` clock, needed by untags |
| `library_info` | the library's id and name |
| `tracks`, `tags` | current values, each editable field with its version (`*_v`, 16 bytes, compared as bytes); a deleted track or tag has no row; `tracks.availability` (`local` or `remote`, not replicated) says whether this device reported having the track's file |
| `track_tag_associations` | per (track, tag, device), that device's latest addition; `track_tags` is a view over it |
| `devices` | every membership ever added: device id, key, name; `removed` ones never come back (the device may be paired again under a new id); `local` marks this copy's own |
| `discovery_secret` | the secret members recognize each other with |
| `remote_storage` | per (blob, device), a device that reported having the audio file (`AcquiredFile`); rows of removed devices stay, readers ignore them |
| `albums`, `artists` | views over `tracks`; `tracks.album_id` and `tracks.artist_id` are generated columns |

## Tests

- `tests/model.rs`: random histories (`tape_catalog_model::random`), each
  device's log appended to a fresh catalog; the catalog must show what the
  model shows, and `rebuild` must leave every projected table unchanged.
  `CATALOG_SEED=<n>` replays one seed.
- `tests/catalog.rs`: the API (writing and reading, reopening, two catalogs
  syncing, refusals, paging).

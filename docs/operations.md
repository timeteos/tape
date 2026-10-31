# Library operations and how they become tables

Every change to a library is recorded as an **operation**. Operations are
appended to the library's log, sent to the other devices, and applied to the
SQL tables on every device ([ADR 0001](decisions/0001-sql-tables-are-the-read-model.md)).
This document lists every kind of operation and what it does to the tables.
The Rust definitions are `OperationKind` in `crates/core/src/lib.rs`.

## What every operation carries

```text
Operation {
    id:    (device, sequence)   "the 42nd operation written by the laptop"
    basis: version vector       what its author had seen when writing it
    kind:  one of the kinds below
}
```

Two values are derived from these fields and used by the merge rules:

- **Concurrent:** two operations are concurrent when neither was in the
  other's basis (two devices edited offline). Only concurrent operations can
  conflict; for the others, the order is known.
- **Version** `(weight of basis, device)`, where the weight is the sum of the
  basis counters. It is a deterministic "who wrote last": an operation always
  has a higher version than everything its author had seen (its basis has at
  least one more operation in it), and the device id breaks ties between
  concurrent operations. Two operations of the same device never tie.

## The tables

Target schema, replicated part only. Local columns (preferences, timestamps)
are left out; there are no file paths ([ADR 0001](decisions/0001-sql-tables-are-the-read-model.md),
consequence 4).

```text
tracks          id, blob_id, size,
                title,  title_version,
                artist_id, album_id, track_number, disc_number, year, duration,
                registration_version,
                cover_blob_id, cover_size, cover_version,
                listen_count, listening_seconds
albums          id, title, artist_id, year            (derived from tracks)
artists         id, name, sort_name                   (derived from tracks)
tags            id, name, name_version
deleted_tags    id                                    (tombstones)
track_tag_adds  track_id, tag_id, add_device, add_sequence
```

A track carries a tag when it has at least one row in `track_tag_adds` for
that tag. This is how removals made on one device do not cancel tags added
concurrently on another (see `RemoveTagFromTrack`).

## The operations

### `RegisterTrack`: a track was imported

Emitted once per imported audio file. Fields: track id (`track:` + hash of the
file), blob id and size, title, artist id and name, album id and title,
track and disc number, year, duration.

- Inserts the `tracks` row, and the `artists` and `albums` rows if they do not
  exist yet. Ids of albums and artists are hashes of their names, so the same
  album imported twice gives the same row.
- Its values have the lowest version, `(0, device, sequence)`. If the row
  already exists (the same file was imported on another device), each field is
  kept or replaced by comparing versions: two registrations are ordered by
  device then sequence, and any edit beats any registration. Counters, tags
  and cover art are never touched.
- The album title, year and artist name it carries follow the same rule on the
  `albums` and `artists` rows, which several tracks share. An album or artist
  is listed while at least one track refers to it.

### `UpdateTrackMetadata`: the user edited a track

Fields: track id, new title (more fields will follow the same pattern).

- `UPDATE tracks SET title = ?, title_version = ? WHERE id = ? AND ? > title_version`

### `SetCoverArt`: a track got its cover art

Emitted by the import when it finds artwork in the file, or when the user picks
an image. Fields: track id, blob id and size of the image.

- Same as a title edit, on `cover_blob_id`, `cover_size`, `cover_version`. The
  image itself is a blob, fetched like audio files.

### `RecordListen` / `RecordListeningTime`: a track was played

Emitted by playback. Fields: track id, a count or a number of seconds.

- `UPDATE tracks SET listen_count = listen_count + ?`. Order does not matter
  for additions, and each operation is applied once per device.

### `RegisterTag`: the user created a tag

Fields: tag id (random), name.

- Inserts the `tags` row with `name_version` = the operation's version.
  Ignored if the id is in `deleted_tags`.

### `RenameTag`: the user renamed a tag

Fields: tag id, new name.

- `UPDATE tags SET name = ?, name_version = ? WHERE id = ? AND ? > name_version`.
  Ignored if the tag was deleted.

### `DeleteTag`: the user deleted a tag

Fields: tag id.

- Inserts the id in `deleted_tags`, deletes the `tags` row and its
  `track_tag_adds` rows. The deletion wins over everything done to the tag
  concurrently: later operations that target it (tag, untag, rename, delete
  again) change nothing and do not fail.

### `AddTagToTrack`: the user tagged a track

Fields: track id, tag id.

- Inserts `(track, tag, this operation's id)` into `track_tag_adds`. Ignored if
  the tag was deleted.

### `RemoveTagFromTrack`: the user untagged a track

Fields: track id, tag id, and the ids of the `AddTagToTrack` operations the
author saw on this track (`removed_adds`).

- Deletes exactly those rows from `track_tag_adds`. If another device tagged
  the track concurrently, its row was not cited and remains, so the tag stays:
  the user who removed it had never seen that addition.
- Causal delivery guarantees the cited additions were applied before the
  removal.

## Gaps between this document and the code

The current SQL projection (`crates/data/catalog/src/projection.rs`) predates
these rules:

| Rule | Current code | Effect |
|------|--------------|--------|
| Versions on title, tag name, cover | Updates in arrival order | Two concurrent renames end up swapped between devices |
| `track_tag_adds` | One `track_tags` row per link, removed by a plain `DELETE` | A removal also cancels additions it never saw |
| Tombstones for deleted tags | None | Tagging a track with a tag deleted concurrently fails, or leaves a link to a missing tag |
| Registration merge | `RegisterTrack` overwrites every field | Importing a file on a second device resets the title edited on the first |
| No paths | `RegisterTrack.source` and `tracks.file_path` | A local path is replicated to other devices |
| Albums and artists | Every registration overwrites title, year, name in arrival order; rows are never removed | Devices disagree on an album's year; albums with no track left stay listed |

The in-memory model (`tape_core::CatalogState`) has the same gaps (it even
resets a track's tags, listens and cover on a second registration) and must
be fixed first, since it is the reference the SQL is tested against.

## Not modelled yet

These operations will be needed; their merge rules are open questions in
[ADR 0001](decisions/0001-sql-tables-are-the-read-model.md):

- deleting a track, and importing the same file again after that;
- editing an album or an artist, and grouping compilations;
- two tags created with the same name on two devices;
- playlists;
- clearing a field (today a missing title in `UpdateTrackMetadata` means
  "unchanged", there is no way to say "empty");
- renaming the library.

# Library operations and how they become tables

Every change to a library is recorded as an **operation**. Operations are
appended to the library's log, sent to the other devices, and applied to the
SQL tables on every device ([ADR 0001](decisions/0001-sql-tables-are-the-read-model.md)).
This document lists every kind of operation and what it does to the tables.
The Rust definitions are `OperationKind` in `crates/core/src/lib.rs`; the
differences between this document and the code are listed at the end.

## What every operation carries

```text
Operation {
    id:        (device: u64, sequence: u32)   12 bytes   "the laptop's 42nd operation"
    timestamp: u64, milliseconds               8 bytes   hybrid clock, see below
    kind:      u8 + the kind's fields                    see "The operations"
}
```

- **Device id:** a random `u64` drawn once by each device. With a handful of
  devices per library a collision is practically impossible. A device
  restored from a backup draws a new one (ADR 0001).
- **Ids of tracks and tags:** the id of the operation that created them,
  e.g. `laptop/42`. Devices number their own operations, so ids never collide
  even when devices are offline.
- **Size:** every field is fixed-size except text (names, titles), which is a
  plain `String`. Operations are encoded in binary, not JSON, and the
  replication protocol compresses each page of operations.

### What an operation's author had seen (its basis)

Merge rules need to know what the author of an operation had seen when it
wrote it: an untag only cancels the tags its author had seen, and an
operation can only be applied after everything it depends on. Operations do
not carry this information themselves, because a version vector grows with
the number of devices. Instead:

- A device's view of the others only changes when it syncs. So before its
  first operation after learning new operations, a device writes an
  **`Observed { clock }`** operation recording what it now knows. That is
  one per sync, not one per edit.
- The **basis** of an operation is then implied: its author's latest
  `Observed` clock, plus the author's own previous operations.
- **Concurrent:** two operations are concurrent when neither is in the
  other's basis (two devices edited offline). Only concurrent operations can
  conflict; for the others, the order is known.
- **Causal delivery** becomes a simple rule: an operation can be applied once
  its author's previous operation has been, and an `Observed` once its clock
  is covered by what this device has applied. By induction, every operation
  is applied after its whole basis.

Example, the laptop's log:

```text
laptop/1   RegisterTag "jazz"
laptop/2   AddTagToTrack
laptop/3   Observed { phone: 40 }              synced with the phone
laptop/4   RenameTag
laptop/5   AddTagToTrack
laptop/6   Observed { phone: 52, tablet: 7 }   synced again
laptop/7   RemoveTagFromTrack
```

The basis of `laptop/5` is its author's latest `Observed` before it
(`laptop/3`) plus its own previous operations: `{ phone: 40, laptop: 4 }`.
That is exactly the version vector it would have carried.

The basis is what the author knew *when it wrote the operation*, not what it
knows now. The laptop knows `phone: 52` today, but when it wrote `laptop/5`
it knew `phone: 40`. If the phone tagged a track at `phone/45`, an untag
written at `laptop/5` must not cancel it (the laptop had not seen it), while
the untag at `laptop/7` does. Each `Observed` freezes the author's knowledge
at that point of its log.

To apply operations, a device only keeps each author's latest `Observed`
(the `observed` table). Operations from one author are applied in order, so
when `laptop/5` is applied, the laptop's latest known `Observed` is still
`laptop/3`; it becomes `laptop/6` only after `laptop/5`.
- **Version** `(timestamp, device)`: the deterministic "who wrote last" used
  wherever the last writer wins. The device id breaks ties between equal
  timestamps.

### The timestamp

The author sets it once, when it creates the operation, and it never
changes:

```text
timestamp = max(author's wall clock in ms, highest timestamp the author has seen + 1)
```

- When clocks are roughly right (devices sync their time), concurrent edits
  are decided by real time: the latest edit wins, as users expect.
- When a clock is wrong, causality still holds: an operation's timestamp is
  always above everything its author had seen, so "I edited it after seeing
  your edit" always wins.
- Convergence never depends on clocks: every device compares the same stored
  numbers. A wrong clock can only pick the wrong winner between two
  concurrent edits of the same field.
- A device whose clock is far ahead (set to 2030) would win every concurrent
  edit and drag everyone's timestamps forward. To contain it, a device
  refuses to *create* an operation when the highest timestamp it has seen is
  more than a day ahead of its own clock, and tells the user their clock or a
  peer's looks wrong. This check happens when writing, never when applying,
  so it cannot make devices diverge.
- It also gives every change a real date ("renamed 3 days ago on the
  phone").

## The tables

Replicated part only. Local columns (preferences, timestamps) are left out;
there are no file paths ([ADR 0001](decisions/0001-sql-tables-are-the-read-model.md),
consequence 4).

```text
tracks          id, blob_id, size, duration,          set once, by the import
                title,         title_version,         one version per
                artist,        artist_version,        editable field
                album,         album_version,
                album_artist,  album_artist_version,
                track_number,  track_number_version,
                disc_number,   disc_number_version,
                year,          year_version,
                cover_blob_id, cover_size, cover_version,
                listen_count, listening_seconds
deleted_tracks  id                                    tombstones
tags            id, name, name_version,
                display_name                          name, or "name - 1" if taken
deleted_tags    id                                    tombstones
track_tag_adds  track_id, tag_id, device, last_add     one row per device that tagged it
observed        author, device, sequence              each author's latest Observed clock
albums          computed from tracks: grouped by (album, album artist, or
                the track artist when there is none), local ids;
                year = the earliest year among its tracks
artists         computed from tracks (artist, album_artist), local ids
```

A track carries a tag when it has at least one row in `track_tag_adds` for
that tag. Each row remembers the sequence of the latest `AddTagToTrack` a
device made for this `(track, tag)`: that is all a removal needs to decide
whether it saw that device's additions (see `RemoveTagFromTrack`). The table
has at most one row per device for each tagged track.

Albums and artists are not replicated: they are groupings of tracks, kept in
tables only so that views can list and sort them quickly.

## The operations

### `RegisterTrack`: a track was imported

Emitted once per imported audio file. Fields: blob id and size, duration,
title, artist, album, album artist, track and disc number, year.

- Inserts a `tracks` row whose id is this operation's id. Every editable field
  starts with this operation's version, so any later edit wins over it.
- The same file imported twice (on two devices offline, or after deleting its
  track) gives two different tracks pointing to the same blob. A re-imported
  track starts with no tags and no listens.

### `SetTrackField` / `ClearTrackField`: the user edited a track

Fields: track id, which field (`u8`), and for `SetTrackField` the new value
(a `String` for title, artist, album, album artist; an integer for numbers
and year). One operation per field, since each field has its own version.
`ClearTrackField` empties a field; title and artist cannot be cleared.

- `UPDATE tracks SET field = ?, field_version = ? WHERE id = ? AND ? > field_version`
  (`NULL` for a clear).
- Editing an album (renaming it, setting "Various Artists" as album artist to
  group a compilation) is one operation per track of the album.
- Ignored if the track was deleted.

### `SetCoverArt`: a track got its cover art

Emitted by the import when it finds artwork in the file, or when the user picks
an image. Fields: track id, blob id and size of the image.

- Same rule as a field edit, on `cover_blob_id`, `cover_size`, `cover_version`.
  The image itself is a blob, stored and fetched like audio files.

### `DeleteTrack`: the user deleted a track

Fields: track id.

- Inserts the id in `deleted_tracks`, deletes the `tracks` row and its
  `track_tag_adds` rows. Operations on that track that arrive later (edits,
  tags, listens made concurrently on another device) change nothing.
- Deletes no file: whether the blob can go is the app's decision
  ([ADR 0003](decisions/0003-device-storage.md)).

### `RecordListen` / `RecordListeningTime`: a track was played

Emitted by playback. Fields: track id, a count or a number of seconds.

- `UPDATE tracks SET listen_count = listen_count + ?`. Order does not matter
  for additions, and each operation is applied once per device.
- Ignored if the track was deleted.

### `RegisterTag`: the user created a tag

Fields: name. The tag id is this operation's id.

- Inserts the `tags` row with `name_version` = this operation's version.
- If another live tag has the same name, the one with the higher version
  gets the display name "jazz - 1" ("jazz - 2" for a third, and so on).
  This is recomputed whenever a tag is created, renamed or deleted, so it
  does not depend on arrival order. The app prevents duplicates on one
  device; this only happens when two devices create "jazz" offline.
- The suffix is only displayed: a tag the user really named "jazz - 1" can
  show the same text as a numbered "jazz". The app should refuse a name that
  equals an existing display name.

### `RenameTag`: the user renamed a tag

Fields: tag id, new name.

- `UPDATE tags SET name = ?, name_version = ? WHERE id = ? AND ? > name_version`,
  then the display names of tags sharing the old or new name are recomputed.
- Ignored if the tag was deleted.

### `DeleteTag`: the user deleted a tag

Fields: tag id.

- Inserts the id in `deleted_tags`, deletes the `tags` row and its
  `track_tag_adds` rows. The deletion wins over everything done to the tag
  concurrently: later operations that target it (tag, untag, rename, delete
  again) change nothing and do not fail.

### `AddTagToTrack`: the user tagged a track

Fields: track id, tag id.

- Sets `last_add` to this operation's sequence in the row
  `(track, tag, author device)` of `track_tag_adds`, creating it if needed.
  Ignored if the track or the tag was deleted.

### `RemoveTagFromTrack`: the user untagged a track

Fields: track id, tag id.

- Cancels the additions its author had seen: for each row of `(track, tag)`
  in `track_tag_adds`, delete it if the remover's basis covers `last_add`
  (that device's latest addition). If that device tagged the track again
  after what the remover saw, the row stays, and so does the tag: the user who
  removed it had never seen that addition.
- The remover's basis is read from the `observed` table (its latest
  `Observed`), plus its own operations.

### `Observed`: what a device knew when it resumed writing

Fields: a clock (the last sequence seen from each device). Written
automatically before a device's first operation after a sync, never by the
user. This is the only operation whose size grows with the number of devices:
it lists every device that ever wrote in the library (up to 65,535; the count
is encoded on 16 bits).

- Replaces the author's row set in `observed`. Changes nothing visible.

## Not modelled yet

- The order of tracks in a playlist. Unordered playlists are tags.
- Renaming the library: not possible for now.

## Open questions

Found while implementing and reviewing the model; each needs a decision.

- **One far-future timestamp blocks writing.** A device refuses to write when
  what it has seen is more than a day ahead of its clock. An operation
  written by a device whose clock said 2030 therefore stops every device that
  receives it from writing until 2030, and the log cannot forget it. It needs
  an escape hatch, e.g. the user confirms their clock is right and the device
  writes anyway, its timestamps dragged forward.
- **Forged operations.** Any peer can push operations under another device's
  id, including ours. Only peers trusted for the library should be served,
  and ideally operations are signed by their author (`net/identity`).
- **Same id, different content.** An operation whose id is already known is
  skipped as a duplicate without comparing its content, so a device that
  reused its id (restored from a backup) goes unnoticed. ADR 0001 calls this
  corruption; detecting it means comparing content on duplicates.
- **Devices are never retired.** `Observed` lists every device that ever
  wrote. Fine for years of normal use; a library that sees thousands of
  devices would need compaction.

## Gaps between this document and the code

The current code predates these rules:

| Rule | Current code | Effect |
|------|--------------|--------|
| Implied basis, `Observed` | Every operation carries its full version vector | Each operation grows with the number of devices |
| Binary, fixed-size fields | JSON, device ids are strings | A tag operation is hundreds of bytes instead of about 45 |
| Untag is `(track, tag)` | `RemoveTagFromTrack` carries the list of additions it cancels | The operation grows with the track's tagging history |
| Ids from the creating operation | Track ids are the hash of the file, tag ids are random, album and artist ids are hashes of their names | Importing the same file twice merges two tracks into one; re-importing after a deletion would bring back the old track |
| Versions on every editable field | Title, tag name and cover are updated in arrival order; other fields cannot be edited | Two concurrent renames end up swapped between devices |
| `track_tag_adds` | One `track_tags` row per link, removed by a plain `DELETE` | A removal also cancels additions it never saw |
| Tombstones | No `DeleteTrack`; `DeleteTag` deletes rows | Tagging a track with a tag deleted concurrently fails, or leaves a link to a missing tag |
| Same-name tags | Not handled | Two "jazz" tags, indistinguishable |
| Albums and artists computed from tracks | Upserted by every registration, in arrival order, never removed | Devices disagree on an album's year; albums with no track left stay listed |
| No paths | `RegisterTrack.source` and `tracks.file_path` | A local path is replicated to other devices |
| One operation per field, clearable | `UpdateTrackMetadata { title: Option<String> }` only | No way to edit other fields or to empty one |

The operation types of this document are in `tape_core::ops`; the catalog
still uses the previous ones (`tape_core::legacy`) until its projection is
rewritten. The reference model, `crates/data/catalog-model`, implements this
document and is what the rewritten SQL will be tested against.

# 0001. Operation log and replication

- Status: Accepted, implemented (`tape.replication/1`). Not implemented:
  rebuilding the tables from the log on a schema change (a catalog of an
  older schema is refused), and starting a device from a snapshot
- Date: 2026-11-08

## Context

A library is shared between devices. Every device can edit it while offline
(import tracks, tag, rename, record listens), and devices reconcile when they
can reach each other.

Two needs pull in different directions:

- **Replication** needs a history of *what happened*: small, idempotent
  operations that can be exchanged in any order and merged without conflicts.
- **The UI** needs the *current state*, fast: track lists of tens of thousands
  of rows, sorted, filtered by tags and text, paginated. These views are served
  by scanning SQL tables. Rebuilding them from a history on every query, or
  keeping a full in-memory model, is too slow and too memory-hungry, especially
  on mobile.

## Decision

Every change to a library is an **operation**, appended to the library's
**log** (the list of every operation, in an order that respects causality).
The SQL tables are a projection of that log. The **replication protocol** is
what makes the logs of all devices hold the same operations.

This record is the one specification of all of it:

- **the log and the tables**: their roles, and the rules they must keep
  (section 1);
- **the operations**: what each one carries, and what it does to the tables
  (sections 2 to 4);
- **how two devices sync**: what reaching a device means, who sends what, and
  in what order (section 5);
- **the API**: what the app calls and provides (section 6), and what the
  protocol needs from the network (section 7).

```mermaid
flowchart TD
    app[tape-app]
    catalog[tape-catalog<br/>log + tables]
    replication[tape-replication<br/>Replicator]
    network[tape-network<br/>LanNetwork, or the simulation in tests]

    app -- "writes operations (section 6)" --> catalog
    app -- "starts syncs, shows activity (section 6)" --> replication
    replication -- "OpLog, adapter CatalogLog (section 6)" --> catalog
    replication -- "Network: request, listen, peers (section 7)" --> network
```

The Rust definitions of operations are `OperationKind` in
`crates/core/src/ops/operation.rs`; the differences between this record and
the code are listed under "Implementation".

### 1. The log and the tables

Each library database holds two representations of the same data, with
distinct roles:

- **The operation log (`operations` table) is the source of truth.** It is
  append-only, it is the only thing the replication protocol exchanges, and
  the UI never queries it.
- **The business tables (`tracks`, `tags`, `track_tag_associations`,
  `devices`, ...) are the read model.** They are a projection of the log,
  maintained incrementally as operations are applied, by one module
  (`crates/data/catalog/src/projection.rs`), and they are what views scan.
  What is computed from these tables (albums, artists) is a materialized
  view, never written to directly ([ADR 0009](0009-database-engine-and-search.md)).

These rules follow, and must hold in the code:

- **The projection depends on the *set* of operations, not on arrival order.**
  Two devices that have applied the same operations, in any causal order, end
  up with identical tables. Concurrent operations can arrive in either order,
  so what each operation does to the tables (section 4) commutes for concurrent
  operations. Applying an operation, appending it to the log and advancing the
  clock happen in one transaction, so a crash cannot apply one twice.
- **The tables can be rebuilt from the log.** Replaying the whole log into
  empty tables produces the same tables as the incremental path. This is how
  schema migrations and corruption are handled.
- **A second, in-memory implementation of the rules checks the SQL.** The merge
  rules are hard to check by reading SQL, and a bug in them is silent: two
  devices just show different libraries. So the same rules are written a second
  time, as maps and sets (the `tape-catalog-model` crate), and tests apply random
  histories (several devices, concurrent edits, random delivery orders) to both:
  any difference is a bug in one of them. When a rule changes, it changes in the
  model first, then in the SQL. The model exists only for these tests: nothing
  but tests depends on it, so it is not compiled into the shipped app.
- **Library tables never mention paths.** A library database describes music,
  not where a device stores it. Tracks and cover art refer to audio and images
  by blob id (the hash of the file); where a file is on a device, and in what
  state, is the business of its storage ([0003](0003-device-storage.md)). What a
  library does record is which device reported having which audio file
  (`AcquiredFiles`, section 4). That is a report: to play a file or to send it to
  a peer, the app always asks the storage.
- **Only these columns may differ between devices:** local preferences
  (`tags.last_used`), bookkeeping timestamps (`created_at_ms`),
  which membership is the device's own (`devices.local`) and
  whether a track's file is on this device (`tracks.on_device`).
  They are excluded from convergence checks. Any new one is added to this list.
- **A device may start from a snapshot** instead of replaying the log. The copy
  must contain the tables, the log and the clock from one consistent point in
  time, so that replication continues from exactly that clock. The copy's own
  membership is not the new device's: it becomes a member under a device id of
  its own, the one marked `local`, and `tracks.on_device` is set again from its
  storage when the library opens.

### 2. What every operation carries

```text
Operation {
    id:        (device: u64, sequence: u32)   12 bytes   "the laptop's 42nd operation"
    timestamp: u64, milliseconds               8 bytes   hybrid clock, see below
    kind:      u8 + the kind's fields                    see section 4
}
```

- **Device id:** the id a device writes its operations under *in this
  library*: 64 random bits, drawn when the device becomes a member (it
  creates the library, or is paired into it), never derived from anything.
  A device has two identities that must not be confused:
  - its **key** (P-256), one per device, for every library: it proves who a
    peer is on the network ([0004](0004-network-and-pairing.md));
  - its **device id**, one per membership: the `device` of its operation
    ids, recorded with its key by `AddDevice`.

  A device that becomes a member again (removed, then paired again; reset
  after a clock problem) gets a new device id, so it starts numbering its
  operations from 1 under an id nobody has seen. It can never reuse an
  operation id it wrote before, even one that only reached a device it
  cannot see: an operation whose id is known is skipped without being
  compared, so a reused id would make devices diverge silently.

  The key is drawn once by each device and kept in its config store, with
  a hash of the identifier the operating system gives the machine (Linux
  `/etc/machine-id`, macOS `IOPlatformUUID`, Windows `MachineGuid`, Android
  `ANDROID_ID`). If the data directory turns up on another machine (copied
  to a new laptop, restored onto a new phone by a backup), the hash no
  longer matches and the device draws a new key: it is a member of nothing
  and is paired again, under new device ids. With a handful of devices per
  library, two equal device ids are practically impossible.
- **Ids of tracks and tags:** the id of the operation that created them,
  e.g. `laptop/42`. Devices number their own operations, so ids never collide
  even when devices are offline, where a single incremental integer would (both
  would create track 57).
- **Size:** every field is fixed-size except text, lyric cue streams, positions,
  `Observed` clocks and canonical id lists (`MAX_FILES_PER_OPERATION` = 900 blobs,
  `MAX_TRACKS_PER_OPERATION` = 900 tracks, `MAX_TAG_ADDS_PER_OPERATION` = 29
  `(track, position)` entries, derived from `MAX_POSITION_BYTES`), each bounded
  so that any valid operation encodes in at most `MAX_OP_BYTES` (30 KiB). The
  bound is checked at compile time: a cap raised too far fails the build.
  Operations are encoded in binary, not JSON (section 5, "Encoding"); pages of
  operations are not compressed.

#### What an operation's author had seen (its basis)

Merge rules need to know what the author of an operation had seen when it
wrote it: an untag only cancels the tags its author had seen, and an
operation can only be applied after everything it depends on. Operations do
not carry this information themselves, because a version vector grows with
the number of devices. Instead:

- A device's view of the others only changes when it syncs. So before an
  operation, if it has applied operations of other devices since its
  previous `Observed`, a device writes an **`Observed { clock }`** operation
  recording what it now knows of the others (never of itself). That is at
  most one per sync, not one per edit.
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
laptop/4   SetTagField (name)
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

#### The version

`(timestamp, device)`: the deterministic "who wrote last" used wherever the
last writer wins. The device id breaks ties between equal timestamps. A value
under this rule is stored with its version and updated only
`WHERE new_version > version`; updating in arrival order would make devices
diverge.

#### The timestamp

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
  edit and drag everyone's timestamps forward. To contain it, a device does
  not apply an operation dated more than a day ahead of its own clock: it
  holds it back, with everything that depends on it (the author's later
  operations, and those of devices that accepted it), as if it had not
  received it yet. The device that started the sync gets it in its report,
  whichever side held it back (section 5), and its app tells the user that
  the clock of that device looks wrong and that its changes are ignored.
  Nothing is lost: the operation is applied once the receiver's clock reaches
  its date minus a day. Devices may disagree for a while on what they hold
  back (their clocks differ), never on what they applied.
- A device whose clock is fixed after writing such operations stays stuck:
  its later operations depend on them, and it refuses to write when what it
  has seen is more than a day ahead of its clock. The user resets it (it
  re-syncs under a new device id and loses the changes it made meanwhile).
  The same refusal stops a device whose clock fell behind (reset to 1970)
  from writing until its clock is fixed.
- It also gives every change a real date ("renamed 3 days ago on the
  phone").

### 3. The tables

The protocol itself never sees tables: it exchanges operations. The tables
are listed here because what each operation means is defined by what it does
to them (section 4).

Replicated part only. Local columns (preferences, timestamps) are left out;
there are no file paths (section 1).

```text
tracks          id, blob_id, size, duration_seconds,  set once, by the import
                lyrics, timed_lyrics,                 nullable TEXT and BLOB
                title,         title_v,               one version per
                artists (8 slots), artists_v,         editable field; the list of
                                                      ADR 0017, not a column
                album,         album_v,
                album_artist,  album_artist_v,
                album_artist_sort_name, album_artist_sort_name_v,
                track_number,  track_number_v,
                disc_number,   disc_number_v,
                year,          year_v,
                cover_blob_id, cover_size, cover_v,
                loudness,      loudness_v,            empty loudness_v: never measured
                elo, elo_duels, elo_v                 empty elo_v: never dueled
plays           id, track_id, device, at_ms,          one row per RecordPlay (one listen)
                seconds
tags            id, name, name_v,
                display_name,                         name, or "name - 1" if taken
                description,   description_v,        optional, one version per
                image_blob_id, image_size, image_v    editable field; the image is not null
track_tag_associations
                track_id, tag_id, device, last_add    one row per device that tagged it
track_tag_positions
                tag_id, track_id,                     where the track sits in the tag,
                position, position_v                  one row per (tag, track)
observed        author, device, sequence              each author's latest Observed clock
devices         id, key, name, name_v,                every membership ever added;
                platform, removed                     platform is null until described
discovery_secret secret, secret_v                     one row at most
remote_storage  blob_id, device                       one row per device that reports
                                                      having the file
play_intents    kind, id, last_played_ms              one row per album, artist or tag
                                                      the user chose to play
```

Views over `tracks`, never written (`albums` and `artists` are materialized,
see [ADR 0009](0009-database-engine-and-search.md)):

```text
albums          grouped by (album, album artist, or the track's first artist
                when there is none); year = the earliest year among its
                tracks; its cover is that of its first track (disc, then
                number) with one, looked up when read
artists         everyone named in a track's artist list or as album artist
                (ADR 0017)
track_tags      the (track, tag) pairs with at least one row in
                track_tag_associations
```

A deleted track or tag leaves no trace: its row goes. Operations reach a
device in a causal order, so one that targets a track was written after its
`RegisterTrack` and arrives after it; a missing row can only mean the track
was deleted. Devices are different: the same membership can be added by two
devices that have not seen each other's operations (the device that joined
and the member that paired it), so a removed membership keeps its row,
marked `removed`, and a later `AddDevice` does not bring it back.

A track carries a tag when it has at least one row in
`track_tag_associations` for that tag. Each row remembers the sequence of the latest `AddTagToTrack` a
device made for this `(track, tag)`: that is all a removal needs to decide
whether it saw that device's additions (see `RemoveTagFromTrack`). The table
has at most one row per device for each tagged track.

A tag's tracks are in the order of their `track_tag_positions` row:
`ORDER BY position, track_id`, the track id breaking ties. Membership and
position are kept apart: a track's position row stays when it is untagged
(see "Positions in a tag"), and a listing only shows the tracks
`track_tags` says carry the tag. An index on `(tag_id, position, track_id)`
lets a tag be listed in order by reading the index, without sorting.

Albums and artists are not replicated: they are groupings of tracks. Their
ids are made from the fields that group them (`<album artist>` NUL `<album>`,
`artist:<name>`), so two devices give the same album the same id.

`devices` also says which membership is this copy's own (`local`, not
replicated): the device id this copy writes its operations under.

`tracks` also has `on_device` (not replicated, 0 or 1): whether the device
storage has the track's file, kept by the app, not by the operations
([0005](0005-downloads.md), section 3, "Arrivals"). It is what the "on this
device" filter reads. A rebuild from the log keeps it.

Membership rows supply discovery candidates and revoked keys. A secret holder
may sync even before its addition arrives; keys with only removed rows are
refused ([0004](0004-network-and-pairing.md)).
Being in this table is not needed to write operations: an operation is
applied whoever its author is, since every device of a library is trusted
alike (see "Known limits").

`discovery_secret` holds the secret members recognize each other with on a
local network ([0004](0004-network-and-pairing.md),
"Finding members again"). It is in a table like the rest so that it can be
read, and debugged, without decoding the log.

### 4. The operations

Each kind is listed once, here, with what it does to the tables: that is the
merge rule. Operations reach a device in a causal order, so only concurrent ones
can conflict.

#### `RegisterTrack`: a track was imported

Emitted once per imported audio file. Fields: blob id and size, duration,
title, the artist list ([0017](0017-track-artists.md): up to eight artists, each
with an optional sort name), album, album artist, optional album-artist sort
name, track and disc number, year, optional cover (`blob` and `size`), optional
plain multiline lyrics, an independent optional timed lyric cue stream, and
an optional loudness (what the file's ReplayGain track gain tag says,
[0007](0007-playback.md), "Volume normalization"). Both lyric fields are set at
registration. The timed stream keeps the source's timestamp unit and the
original cue order and text.

- Inserts a `tracks` row whose id is this operation's id, including its cover
  and loudness when present. Every editable field (including `cover_v`) starts
  with this operation's version, so any later edit or clear wins over it. A
  track without a loudness is left to measure.
- `on_device` starts as the other tracks of the blob say, else as this device's
  own report says: a track received for a file the device has is on it at
  once. The app then sets it from the storage (`AcquiredFiles`).
- The same file imported twice (on two devices offline, or after deleting its
  track) gives two different tracks pointing to the same blob, which a device
  stores once ([0003](0003-device-storage.md)); the user deletes the duplicate.
  A re-imported track starts with no tags and no listens.

#### `SetTrackField`: a field of a track changed

Fields: track id, which field (`u8`), and the new value: a required `String`
for the title; the artist list ([0017](0017-track-artists.md)), replaced as a
whole under one version `artists_v`; `Option<String>` for album, album artist
and the album-artist sort name; `Option<u32>` for track number, disc number and year; `Option<(blob,
size)>` for the cover art; `Option<i16>` (hundredths of LUFS) for the loudness;
`Option<(u16, u32)>` (rating, duels) for the Elo rating.
One operation per field, since each field has its own version. Writing `None`
empties the field; the title has no empty form. Optional text values
have one representation of empty: `Some(text)` with empty or whitespace-only
text is invalid (writers emit `None`).

- `UPDATE tracks SET field = ?, field_v = ? WHERE id = ? AND ? > field_v`
  (`NULL` for `None`). The loudness's version is empty until the first
  measure: lower than any other, it needs no other guard. The cover is stored
  in two columns (`cover_blob_id`, `cover_size`) under one version, `cover_v`.
- The loudness (field 9) is the app's, never a user's: the integrated loudness
  in hundredths of LUFS, an `i16`, written from the tags at import or by the
  desktop's measuring ([0007](0007-playback.md), "Volume normalization").
  `Loudness(None)` means "measured, and there is none" (silence, audio that
  cannot be decoded): `loudness` is `NULL` and `loudness_v` is set, so no device
  measures it again. Metadata editing refuses it.
- The Elo rating (field 10) is what the duels the user decides say of a
  track: shown two tracks, the user prefers one, or neither (a draw). The
  author reads both ratings under its write lock, computes the new ones
  (`tape_core::Elo::duel`: K = 40 for a track's first 10 duels, 24 up to
  30, 16 after) and writes one `SetTrackField` per track, in one write. Its
  version is empty until the first duel, like the loudness's; `None`
  (`elo` and `elo_duels` `NULL`, `elo_v` set) means "as if it never
  dueled". Last writer wins, as for every field: when two devices decide
  duels involving the same track while offline, the track keeps the
  rating of the later duel and the earlier one's effect on it is lost (its
  opponent keeps its own). That is accepted for a preference ranking.
  Metadata editing refuses it.
- The user edits fields; imported covers arrive inline on `RegisterTrack`, and
  later edits use `SetTrackField`. The image itself is a blob, stored and
  fetched like audio files.
- Editing an album (renaming it, setting "Various Artists" as album artist to
  group a compilation) is one operation per track of the album. A track imported
  concurrently with such an edit keeps the old values; that is visible and the
  user can edit it.
- Ignored if the track was deleted.

#### `DeleteTrack`: the user deleted tracks

Fields: a list of track ids, not empty, strictly increasing, of at most
`MAX_TRACKS_PER_OPERATION` (900). Deleting more tracks writes one operation per
chunk.

- Deletes the `tracks` rows and their `track_tag_associations`,
  `track_tag_positions` and `plays` rows. Operations on a deleted track that
  arrive later (edits, tags, moves, listens made concurrently on another device)
  change nothing.
- Deletes no file: whether the blob can go is the app's decision
  ([0003](0003-device-storage.md)).

#### `RecordPlay`: a track was listened to

Emitted by the app from what the player reports. Fields: `track` id and
`seconds` (whole seconds heard; may be 0 for a sub-second track).

**What counts as a listen.** The unit is a *play*: one occurrence of a
track that started playing (the player's `Started`) until another track
starts or playback stops. A track skipped through without starting is not
a play. Starting the track playing over (a click on it, "previous" after
3 seconds, `Repeat::One` looping) ends its play and begins a new one, so
the same track heard twice in a row is two plays; any other seek stays
within the play.

- **Heard time** of a play: the time it actually played, with paused and
  interrupted time excluded. A seek does not count as heard: jumping to
  the end of a track hears nothing.
- **A play is a listen** once its heard time reaches half the track's
  duration or 4 minutes, whichever is shorter (the rule Last.fm uses,
  without its 30-second minimum: a 20-second interlude counts after 10
  seconds). A track whose duration is unknown counts after 4 minutes. A
  play counts at most one listen.

**When it is written.** Heard time is kept in memory only: nothing is
written while playing, on pause, or on interruption. When a play ends
(another `Started`, `Stopped`, lag recovery, or a normal library close or
app quit), the app writes exactly one `RecordPlay { track, seconds }` if
and only if its heard time reached the threshold, with `seconds` equal to
the whole seconds of the play's total heard time (including time heard
after the threshold). A play that never reached the threshold writes
nothing.

A normal library close or app quit ends the current play like `Stopped`
and drains queued catalog writes while the library is still open, before
aborting session tasks. Concurrent close callers share one
drain-then-abort operation. Waiting for in-flight playback commands and
draining the writer share one three-second deadline (a library being
replaced when the app quits shares it too); what is stuck past it is
logged and shutdown continues, so writes still pending then may be lost.

**Accepted loss.** A play still in memory when the app is killed (a crash,
or the mobile OS killing a paused app) is lost. Exactness is not required
for these for-fun statistics, so no local checkpoint or persistence table
is kept to avoid it.

**What it does to the tables.**

- Inserts one `plays` row, keyed by the operation's id: its track, its
  author device, its timestamp as `at_ms` (when the play ended), and
  `seconds`; increments `tracks.listens` by 1. An insert keyed by the
  operation does not depend on order, and a rebuild gives the same rows.
- Ignored if the track was deleted; `DeleteTrack` deletes the track's rows.
  Either order gives no row.

Every row in `plays` is one listen: a track's listen count is the number
of its rows (projected onto `tracks.listens`), listening time is the sum
of `seconds`, when it was last played is the latest `at_ms` among its
rows, and statistics over a period aggregate rows by `at_ms`.

#### `RecordPlayIntent`: the user chose to play an album, an artist or a tag

Records a choice, not what was heard: listens are `RecordPlay`. Fields:
the source, one of

- `Album(id)`, `Artist(id)`: the browsing id as a text
  (`<album artist>` NUL `<album>`, `artist:<name>`, or one of the ids for
  missing names; section 3);
- `Tag(id)`: the tag id.

**When it is written.** When the user presses Play or Shuffle
(`Play(Canonic)`, `Play(Random)`) and the current view is:

| View | Source |
|------|--------|
| an album page | `Album` |
| an artist page | `Artist` |
| the library, any tab, with exactly one tag selected | `Tag` |

Nothing else writes it: not a click on a track (`StartingAt`), not the
library with no tag, "Untagged" or several tags (that is the whole library,
or a mix), not "Play next" or "Add to queue". The source is taken from the
view when the command is captured, like the tracks it plays (ADR
[0007](0007-playback.md)). It is written once the tracks are handed to the
player: not when the user refuses to replace the tracklist, nor when the
view has no track on this device. A player that then fails to start (no
audio device) does not take it back. It is written by a task of its own,
so later playback commands do not wait for it; a failed write is logged,
and one still running when the library closes may be lost. A browsing id
longer than `MAX_BROWSING_ID_BYTES` (4,224 bytes) cannot be written: the write
fails and is logged.

**What it does to the tables.**

- Inserts the `play_intents` row `(kind, id)` with `last_played_ms` = the
  operation's timestamp, or raises an existing row's to it if greater. A
  maximum does not depend on order.
- `Tag`: ignored if the tag was deleted; `DeleteTag` deletes the row. Either
  order gives no row.
- `Album`, `Artist`: no check. An album or artist is a grouping, not a row
  that can be deleted (section 3). A row whose id no longer names an album
  or artist (renamed since) is kept, and matches again if tracks take those
  names back; readers join it with `albums` or `artists`. Renaming an album
  or artist therefore loses when it was last played.

#### `SetArtistField`: an artist's photo or banner changed

Fields: artist browsing id (at most `MAX_BROWSING_ID_BYTES`), which slot (`u8`:
0 default image, 1 banner), and `Option<(blob, size)>`. Each slot has its own
version in `artist_images`.

- Upserts the `artist_images` row and updates the targeted slot when the
  operation's version is higher than that slot's stored version (`NULL` clears
  it).

#### `RegisterTag`: the user created a tag

Fields: name and image (a blob and its size). The tag id is this operation's
id. Every tag has an image from its creation: the app generates a picture
when the user creates the tag.

- Inserts the `tags` row with `name_v` = this operation's version, and
  `description_v` and `image_v` too: no description, the image of the
  operation, and any later edit wins over them.
- If another live tag has the same name, the one with the higher version
  gets the display name "jazz - 1" ("jazz - 2" for a third, and so on).
  This is recomputed whenever a tag is created, renamed or deleted, so it
  does not depend on arrival order. The app prevents duplicates on one
  device; this only happens when two devices create "jazz" offline.
- The suffix is only displayed: a tag the user really named "jazz - 1" can
  show the same text as a numbered "jazz". The app should refuse a name that
  equals an existing display name.

#### `SetTagField`: a tag's name, description or image changed

Fields: tag id, which field (`u8`), and the new value: a required `String` for
the name (non-empty, at most `MAX_TAG_NAME_CHARS`), `Option<String>` for the
description (`None` removes it; `Some` must not be empty or whitespace-only),
or `(blob, size)` for the image. One operation per field, since each field has
its own version. The image is never cleared: the user replaces it, with a
chosen or a newly generated picture.

- `UPDATE tags SET field = ?, field_v = ? WHERE id = ? AND ? > field_v`
  (`NULL` for `Description(None)`). When the name changes, the display names of
  tags sharing the old or new name are recomputed. The image is stored in two
  columns (`image_blob_id`, `image_size`, both `NOT NULL`) under one version,
  `image_v`.
- Description and image are shown with the tag, on every device; only the
  description is optional. The app keeps a description to one line of plain
  text, at most 240 characters (line breaks become spaces); the operation itself
  only has the general text limit.
- The image is a cover: a blob, prepared and stored like a track's cover
  art (any device prepares and places one, [0006](0006-importing-files.md)),
  and downloaded by every device of the library ([0005](0005-downloads.md),
  "Covers").
- Ignored if the tag was deleted.

#### `DeleteTag`: the user deleted a tag

Fields: tag id.

- Deletes the `tags` row and its `track_tag_associations`,
  `track_tag_positions` and `play_intents` rows. The deletion wins over everything done to the
  tag concurrently: later operations that target it (tag, untag, move,
  rename, delete again) change nothing and do not fail.

#### Positions in a tag

A tag orders its tracks: it is what a playlist is. Each track of a tag has
a **position**, chosen by the device that adds or moves it, and the newest
position wins (`position_v`, the version of the operation that wrote it).

A position is a byte string, compared byte by byte (a string that is a
prefix of another comes first), which is what SQLite and Turso do for
`BLOB`s and what `ORDER BY position` uses:

```text
position = whole       8 bytes: an i64, big-endian, sign bit flipped
         + fraction    0 or more bytes, never ending with a 0 byte

  whole 0, no fraction          80 00 00 00 00 00 00 00
  whole 1, no fraction          80 00 00 00 00 00 00 01
  whole 0, fraction 0.5         80 00 00 00 00 00 00 00 80
  whole -1, no fraction         7f ff ff ff ff ff ff ff
```

Flipping the sign bit makes the byte order of the whole part its numeric
order. A fraction never ends with a 0 byte, so two different strings are
two different numbers, and between any two positions there is another
one (within the limits below). The author picks positions as follows
(`tape_core::ops::position`):

- **The first track of an empty tag**: whole 0.
- **After the last track** (adding, moving to the end): the last position's
  whole part + 1, no fraction. Appending never makes positions longer.
- **Before the first track**: its whole part − 1, no fraction.
- **Between two tracks `a < b`**: whole(a) + 1 with no fraction if that is
  below `b`; otherwise whole(a) with a fraction between a's fraction and b's
  (or 1, when b's whole part is larger). The fraction is built digit by digit:
  where the two bounds' digits differ by 2 or more, take the middle digit and
  stop; otherwise copy the lower bound's digit and go on (once a copied
  digit is below the upper bound's, the upper bound becomes 256 for the next
  digits).
- **n tracks moved into one gap**: the middle one first, then each half the
  same way, so the positions grow by log₂(n) bits, not n.

A position only grows when tracks keep being moved into the same gap: about
one bit per move there, so a byte for 8 moves. It is bounded to
`MAX_POSITION_BYTES` (1,024 bytes, a whole part within i64): about 8,000 moves
into one gap, or 2^63 appends. Past that the app refuses the change with an
error; it does not renumber.

Two devices that add tracks to the same tag while offline both append after
the same last track: their tracks get equal positions and are ordered by
track id. To move a track between two tracks with equal positions, the app
first gives the run of tracks sharing that position distinct positions,
in their current order, between the positions around the run (one
`MoveTrackInTag` each, in the same write).

Membership and position are separate. A `RemoveTagFromTrack` leaves the
position row: deleting it would make the result depend on arrival order (an
untag, then a concurrent move, would leave a row; the move, then the untag,
would not). The row is not shown, since the track is not in `track_tags`;
tagging the track again writes a new position. Only `DeleteTrack` and
`DeleteTag` delete position rows.

Both `AddTagToTrack` and `MoveTrackInTag` write a position the same way:

```sql
INSERT INTO track_tag_positions (tag_id, track_id, position, position_v)
SELECT ?tag, ?track, ?position, ?version
WHERE EXISTS (SELECT 1 FROM tracks WHERE id = ?track)
  AND EXISTS (SELECT 1 FROM tags WHERE id = ?tag)
ON CONFLICT (tag_id, track_id) DO UPDATE
  SET position = excluded.position, position_v = excluded.position_v
  WHERE excluded.position_v > track_tag_positions.position_v;
```

#### `AddTagToTrack`: the user tagged tracks

Fields: tag id, and a list of `(track id, position)` entries, not empty, with
track ids strictly increasing, of at most `MAX_TAG_ADDS_PER_OPERATION` (29,
derived from `MAX_OP_BYTES` and `MAX_POSITION_BYTES`: 21-byte header + 12-byte
tag id + 2-byte count + 29 × (12 + 2 + 1,024) = 30,137 ≤ 30,720 bytes). Tagging
more tracks writes one operation per chunk.

- For each live track (if the tag is live), sets `last_add` to this operation's
  sequence in `(track, tag, author device)` of `track_tag_associations`,
  creating it if needed.
- Writes each entry's position (see "Positions in a tag"): the author appends
  the tracks after the tag's last track, in order. The app skips tracks that
  already carry the tag, which would move them to the end.
- Entries whose track was deleted, or the whole operation if the tag was
  deleted, change nothing.

#### `MoveTrackInTag`: the user moved a track within a tag

Fields: track id, tag id, position.

- Writes the position (see "Positions in a tag"), whether or not the track
  carries the tag when the operation arrives: membership must not decide,
  since a concurrent untag may arrive before or after it.
- Ignored if the track or the tag was deleted.
- Moving a track to another place is one operation; moving n tracks is n.

#### `RemoveTagFromTrack`: the user untagged tracks

Fields: tag id, and a list of track ids, not empty, strictly increasing, of at
most `MAX_TRACKS_PER_OPERATION` (900). Untagging more tracks writes one
operation per chunk.

- For each track in the list, cancels the additions its author had seen: for
  each row of `(track, tag)` in `track_tag_associations`, delete it if the
  remover's basis covers `last_add` (that device's latest addition). If that
  device tagged the track again after what the remover saw, the row stays, and
  so does the tag: the user who removed it had never seen that addition. A
  plain `DELETE` of the link would cancel additions the remover never saw.
- The remover's basis is read from the `observed` table (its latest
  `Observed`), plus its own operations.

#### `AddDevice`: a device joined the library

Fields: the device id, the device's key (P-256, compressed, 33 bytes) and
its name.

Written:

- by every device for itself, as the first operation of its copy: when it
  creates the library (it draws its device id), and when it joins it
  (under the device id the member that paired it drew);
- by the member that pairs a device: it draws the new member's device id
  and sends it at pairing, with its own;
- by the device that joined, for the member that paired it, so that it
  trusts that member before its first sync.

Applying it:

- Inserts the `devices` row `(id, key, name)` with `name_v` = this
  operation's version. If the row exists (the same membership written by
  the joiner and by the member that paired it), only the name is updated,
  if the version is higher and the device has not described itself yet
  (`platform IS NULL`, see `DescribeDevice`).
- A removed membership stays removed: the row keeps saying `removed`. Its
  name still follows the same rule, though nobody sees it, so that every
  device ends with the same row whatever order the operations came in.
- A key may have several rows: a device removed and paired again has its
  old id `removed` and a new one. The member that
  pairs a device whose key already has rows writes `RemoveDevice` for each
  old id in the same batch (without a new discovery secret, see
  `RemoveDevice`), so that one key has one member row, except
  after two concurrent pairings of the same device, which both stay (the
  same device listed twice; removing one leaves the other).

**Trust**: a peer that proves the library secret and possession of its key may
sync unless that key has removed memberships and no active membership locally.
Unknown keys are accepted: an offline device may have missed their additions.
An active row permits a key paired again. The network proofs and per-request
checks are specified in [0004](0004-network-and-pairing.md).

#### `DescribeDevice`: what a device says about itself

Fields: device id, name, platform (1 Linux, 2 macOS, 3 Windows, 4 Android,
5 iOS). Only the device itself writes it: `device` must be the author, or
the operation is invalid. It is written at start and when the user renames
the device.

- `UPDATE devices SET name = ?, platform = ?, name_v = ? WHERE id = ? AND
  (platform IS NULL OR name_v < ?)`, also on a removed membership, where it
  changes nothing visible (see `AddDevice`).
- Why: the names written at pairing (by the joiner and by the member that
  paired it) are guesses. The device's own description wins over them in
  any delivery order: a described row ignores later `AddDevice` names, and
  the first description replaces whatever name pairing left, whatever its
  version.

#### `RemoveDevice`: a device was removed from the library

Fields: device id. Written by any member ("this phone was lost"), by the
device itself to leave the library, or by the member that pairs a device
again (see `AddDevice`).

- Marks the `devices` row `removed`; the row stays. It exists: whoever
  removed the device had applied its `AddDevice`, so the receiver has too
  (causal delivery). The removal wins over everything concurrent: a later
  `AddDevice` or `DescribeDevice` for that id does not make it a member
  again (only its hidden name still follows the versions, see `AddDevice`).
  It removes a membership, not
  a key: the device may be paired again, and becomes a member under a new
  device id.
- It takes effect as it propagates: it stops direct syncing with the
  removed key, member by member, as each learns it. A member that has not
  received it yet still syncs with the removed device. When the removed device
  learns its removal through replication, it forgets and deletes its local
  library and files unused by its other libraries. It can no longer sync with
  devices that know its key was removed. A device that leaves by
  itself, after a last sync bounded at 5 seconds, deletes its copy of the
  library and the files no other library of the device uses
  ([0003](0003-device-storage.md)).
- Removal does not filter operations: every operation of the removed
  device id is applied like any other wherever it arrives, also when a
  member that still synced with the device relays it later. Paired again,
  the device replaces its copy with the library as a member has it, and
  later receives what other members relay, its own old operations
  included (under its old id: nothing collides). Only what it wrote that
  never left its old copy is lost.
- Removal and leave never change the library's discovery secret.

#### `InitializeDiscoverySecret`: the library's lifetime credential

Fields: the secret, 32 random bytes from the operating system's secure generator.
Drawn once at library creation, right after its first `AddDevice`.
A joiner records the identical secret received in the pairing welcome in the
same transaction as its own membership, before its first sync. A catalog with
a committed local membership therefore also has its credential after restart.

- The catalog initialization API is idempotent for the same secret and refuses
  a different one. There is no rotation API or operation.
- The projection keeps the lowest version (timestamp, then author id) of the
  initialization operations, so replay and arbitrary causal arrival orders
  converge. Every legitimate initialization carries the same creation secret;
  higher-version operations cannot replace it. A malicious member can forge a
  lower-version initialization with a different secret; hostile member operations
  are outside the trust model. This operation remains separate because
  each replica's local `library_info` is not a replicated creation operation.
- The secret is a sync credential as well as a discovery secret. It travels only
  inside authenticated encrypted channels; its network use and security limits
  are specified in [0004](0004-network-and-pairing.md).
- A member offline during removals keeps the same credential. Discovery can
  reconnect members after both restart on new ports, without any surviving
  remembered address.

#### `AcquiredFiles`: a device reports having audio files

Fields: a list of blob ids, not empty, sorted, without duplicates, of at most
`MAX_FILES_PER_OPERATION` (900). A longer report is several operations, written
together. The cap keeps the operation under `MAX_OP_BYTES` and lets the projection
bind one placeholder per blob (SQLite's classic limit is 999 bound parameters).
The device is the operation's author: a device only ever reports for itself, so
two devices never write about the same row and there is nothing to merge. Covers
are not reported.

A device writes it only for a file that its storage says is `present`, that
this library uses, and that it has not reported yet, so that a library never
learns about the files of another one. The files that arrive (imported,
downloaded, found already here) wait in the session's arrivals and are
reported together ([0005](0005-downloads.md), section 3, "Arrivals"): in one
transaction with the `RegisterTrack` of the imported ones, so an imported
track is never there without its report, when 900 files wait, 128 seconds
after the first, or when nothing is left to import or download. Files are
found already here:

- when the user asks to download a file that is already `present`, which makes
  that download instantaneous;
- when another device registers a track for a file this device has;
- when the library opens, for every file `on_device` and not reported. This
  is how the device catches up with what happened while the library was closed:
  a mobile system finishing downloads after the app was killed, a crash between
  the storage and the log, a file brought by another library, a device paired
  again under a new id. It runs in the background, so that opening a large
  library does not wait for it. The session listens for finished downloads
  before it starts, so that no file falls between the two.

The file plays before it is reported: what plays is what the storage has. A
refused write (the wall clock, section 2) does not fail the download or the
import: the next time the library opens catches up.

Applying it inserts the rows `(blob, author)` in `remote_storage`, those that
are not there, in one statement. Whether a track uses a blob does not matter,
and `DeleteTrack` does not touch these rows: the result must not depend on
arrival order. It does not touch `on_device`.

It is a report, not a fact about the disk. A file that went `missing`
([0005](0005-downloads.md), section 3) stays reported; the track shows as
missing and refuses to play. A device reported in
`remote_storage` may not be able to send the file either (it has another library
open, or the file is gone). So the UI says "reported on this device", only members
are shown (rows of a `removed` device are ignored when reading), and only the
ticket says whether a download can happen ([0005](0005-downloads.md), section 5).

#### `ReleasedFiles`: a device no longer has audio files

Fields: a list of blob ids, with the rules of `AcquiredFiles`. The device is the
operation's author.

Written only when the app deletes the file itself, before deleting it, and only
for the files this device reported: a crash in between leaves the file `present`
and unreported, and the next opening reports it again. Never when a file is found `missing`, since looking at a file must not write
to the log, and never by `DeleteTrack`: another track or another library can use
the blob. The writer is the user's command to delete the files of some tracks
from the device (`DeleteFiles`: a track's, an album's, …, the library's;
[0005](0005-downloads.md), Consequences), which writes it after its checks and
before deleting, in the transaction that clears `on_device`. If a deletion then
fails, the file joins the arrivals again.

Applying it deletes the rows `(blob, author)` from `remote_storage`, in one
statement.

#### `Observed`: what a device knew when it resumed writing

Fields: a clock: the last sequence applied from each *other* device. It
never includes its own author (an `Observed` that does is invalid, section
5). Written automatically before an operation when the device has applied
operations of others since its previous `Observed`, never by the user. This
is the only operation whose size grows with the number of devices: it lists
every other device that ever wrote in the library, as far as its author
knows (up to `MAX_DEVICES`, 1,024).

- Replaces the author's row set in `observed`. Changes nothing visible.

### 5. How two devices sync

Devices do not stay in touch: there is no session, no "online" state and no
notification. A device that wants to exchange operations sends requests to
another one, which answers them. Everything below follows from that.

#### What "reaching" a device means

Device A **reaches** device B when a request from A gets an answer from B.
That takes three things:

1. **A has an address where B listens.** A tries the addresses it remembers
   for B, at most 4, in order, 3 seconds each.
   [0004](0004-network-and-pairing.md), "Finding members again", says how
   addresses are learned.
2. **They authenticate the open library and their keys.** The network protocol
   in [0004](0004-network-and-pairing.md) proves the secret before revealing keys.
   A checks B's expected key before revealing its own. A secret holder's key
   need not already be in B's log; locally removed keys are refused, at
   connection time and on every request.
3. **B runs with this library open**, so it serves the protocol for it.

Nobody knows whether a device can be reached except by trying: `Activity`
(section 6) only says how the last attempt ended. Reaching is also not
symmetric: behind a firewall, A may reach B while B cannot reach A. They still
sync, since a sync goes both ways, but only when A starts it.

| When A's request fails because | A sees |
|--------------------------------|--------|
| no remembered address answers (B is off, asleep, moved) | `Unreachable` |
| B does not trust A's key: A was removed, B has opened no library since it started, or B has another library open that A is not a member of | `Unreachable` or `Timeout`: B closes the connection or refuses the request, which A cannot tell from B being gone |
| B closed the library and has none open | `NoHandler` |
| B has another library open, which A is a member of too | `WrongLibrary` |

A connection belongs to the device that opened it and carries only its requests:
A to B and B to A are two connections. It stays open between syncs (pinged every
20 seconds, dropped after 10 seconds without an answer), so most requests do not
reconnect. A transport failure, a timeout or a refusal drops it, and the next
request connects again from the first address. `NoHandler` and errors of the
protocol itself do not drop it.

#### Who starts a sync, and when

Neither device leads. Each device with a library open does two independent
things:

- **It answers** the requests other devices send for that library, one at a
  time. It is then the **peer**.
- **It runs rounds.** A **round** syncs with every member in turn; the device is
  then the **requester** of each sync. Dial targets are the rows of `devices`
  not `removed` (section 3), plus peers authenticated by discovery whose
  membership operations have not arrived yet. Pairing records the inviter before the first sync.
  Incoming secret holders may be unknown locally. The app supplies the network's
  credential and removal policy (section 7); replication does not decide trust.

A round runs when the library opens, then again when one of these comes first:

- 30 seconds have passed since the previous round ended;
- a local change: the round starts 500 ms later, so that a burst of edits goes
  in one round;
- discovery finds a member at a new address;
- a download failed with a member (no answer, a transfer cut short; not "does
  not have the file"): it may be gone, and the UI should say so now, not
  within 30 seconds. A burst of failures gives one extra round. A failed sync
  never starts a round, or a gone member would make rounds loop.

A change made, a member found or a download failure during a round waits for
that round to end, and a sync that takes more than 120 seconds is dropped. This
is the app's policy (`crates/app/src/devices/sync.rs`), not the protocol's. It means
that:

- **Two devices that reach each other both sync**, independently, sometimes at
  the same moment, which is safe. One sync is enough to level them, so the other
  one usually finds nothing to do. The 30 seconds count from the end of a round,
  and a round lasts as long as its syncs, so the time between two syncs with a
  given member can be longer.
- **A device tells nobody that something changed.** A local change goes out as
  the push of the writer's own round. It reaches a reachable member about half a
  second later when no round is running and the members before it answer; later
  when a round is running, or when a member earlier in the round is slow or away
  (up to 3 seconds per address).
- **The receiver finds out from its log.** When operations arrive (pulled, or
  pushed by a peer), the app refreshes the member list and the views about half
  a second later, once any round in progress has ended. It does not start a
  round for that.

#### One sync, message by message

A **sync** is started by one requester, with one peer, for one library. It goes
both ways. The requester sends every request; the peer only answers, and keeps
nothing between two requests: each one carries all the peer needs.

1. **Hello**: the requester asks for the peer's clock (the last sequence
   it holds from each device).
2. **Pull**: the requester sends its own clock and receives, page by page,
   the operations it is missing, in causal order, until the peer says there
   are no more. It processes each page as below, and appends what is ready.
3. **Push**: from the peer's clock, the requester sends, page by page, the
   operations the peer is missing. The peer processes each page the same
   way, appends what is ready, and answers with its new clock. With nothing to
   send, the requester sends no `Push`.

```mermaid
sequenceDiagram
    participant R as Requester
    participant P as Peer
    R->>P: Hello { library }
    P-->>R: Hello { clock }
    loop until more = false
        R->>P: Pull { library, known: its clock + held back, limit }
        P-->>R: Operations { operations, more }
        Note over R: processes the page, appends what is ready
    end
    loop while the peer misses operations
        R->>P: Push { library, operations, held }
        Note over P: processes the page, appends what is ready
        P-->>R: Pushed { clock, stopped_at, held }
    end
```

After a successful sync, if neither log changed meanwhile, both devices hold the
same operations, except what one of them held back. What the peer writes after
the last pull waits for the next sync. A sync carries the operations of every
author, not only the two devices' own, so operations travel through devices: a
laptop and a tablet that never reach each other converge through a phone that
reaches both. A sync that stops halfway keeps the pages already appended, and the
next one starts from the clocks.

#### Example: a tag created on the laptop

The laptop and the phone are on the same network, both with the library open and
up to date, and neither has a round in progress. The laptop has written 40
operations, the phone 12, and the laptop's latest `Observed` already covers
`phone/12` (otherwise it writes a new one first, as `laptop/41`).

```mermaid
sequenceDiagram
    participant L as Laptop
    participant P as Phone
    Note over L: The user creates a tag: RegisterTag is written<br/>as laptop/41, and the tables are updated
    Note over L: 500 ms later, a round starts
    L->>P: Hello { library }
    P-->>L: Hello { clock: laptop 40, phone 12 }
    L->>P: Pull { library, known: laptop 41 and phone 12, limit: 256 }
    P-->>L: Operations { nothing, more: false }
    L->>P: Push { library, laptop/41, held: nothing }
    Note over P: Appends laptop/41, updates its tables
    P-->>L: Pushed { clock: laptop 41 and phone 12, stopped_at: none, held: nothing }
    Note over P: About 500 ms later, refreshes its views
    Note over P: At most 30 s later, its own round starts
    P->>L: Hello { library }
    L-->>P: Hello { clock: laptop 41, phone 12 }
    P->>L: Pull { library, known: laptop 41 and phone 12, limit: 256 }
    L-->>P: Operations { nothing, more: false }
    Note over P: Nothing to push: no Push is sent
```

#### When a device was away

| Situation | What happens |
|-----------|--------------|
| The phone comes back at the same address, app running | The next round of either device syncs them: within 30 seconds, unless a round in progress takes longer. |
| The phone's app opens | Its first round starts at once: it pulls what it missed and pushes what it wrote. |
| Only the phone moved | The laptop's requests fail. The phone's round reaches the laptop at its remembered address, and the laptop remembers the phone's new address from that request. |
| Both moved | All requests fail. Each one's mDNS announcement is recognized by the other, which remembers the address and starts a round, once any round in progress has ended. |
| They are on different networks | They do not reach each other, and each keeps trying ([0004](0004-network-and-pairing.md)). |
| The phone was just paired | It trusts the member it joined from. Its first round pulls the whole log and pushes the operations it just wrote. |

#### Processing a received page

The receiver walks the page in order, starting from its own clock, and for each
operation:

1. **Valid?** An operation that is not valid stops the page there (checks
   below).
2. **Already here?** An operation whose id the receiver holds is skipped,
   without comparing its content.
3. **Ready?** It is ready when the receiver holds its author's previous
   operation (sequence − 1) and, for an `Observed`, everything its clock
   lists (section 2, "What an operation's author had seen").
4. **Dated too far ahead?** A ready operation dated more than a day after
   the receiver's clock (24 × 3,600,000 ms) is **held back**: treated as not
   received (section 2, "The timestamp"). An operation that is not ready
   only because it depends on held-back operations is held back too.
   Otherwise a ready operation is kept, and counts as applied for the next
   ones of the page.
5. An operation that is not ready for another reason stops the page there:
   later ones may depend on it.

Where the page stops differs by side. The **requester** pulling a page that
stops appends nothing of that page and gives up (below). The **peer**
receiving a pushed page that stops appends what was kept before that point,
and answers with `stopped_at`.

The validity checks, which depend on no other operation:

- the sequence is not 0;
- every ordinary text field holds at most `MAX_TEXT_BYTES` (2,048 bytes of UTF-8);
  browsing ids in `RecordPlayIntent` and `SetArtistField` are non-empty and hold
  at most `MAX_BROWSING_ID_BYTES` (4,224 bytes);
- each lyric field holds at most 8 KiB (UTF-8 for plain text and encoded bytes
  for timed lyrics), has no NUL in its text and is absent or nonempty;
- titles (`RegisterTrack`, `SetTrackField`), tag names (`RegisterTag`,
  `SetTagField`) and device names are not empty; optional text fields (`album`,
  `album_artist`, sort names, tag `description`) reject `Some(text)` when empty
  or whitespace-only (empty is `None`); an artist list follows the rules of
  [0017](0017-track-artists.md) (at most 8 artists, non-blank names, no name
  twice, names and sort names within `2 × MAX_TEXT_BYTES` together);
- every id list (`AcquiredFiles`, `ReleasedFiles`, `DeleteTrack`,
  `RemoveTagFromTrack`, `AddTagToTrack`) is non-empty, strictly increasing by
  id, and within its cap (900 blobs, 900 tracks, 29 tag entries);
- every position is valid and holds at most `MAX_POSITION_BYTES` (1,024 bytes);
- an `Observed` does not list its own author, and lists at most `MAX_DEVICES`
  (1,024) devices;
- an `AddDevice` key starts with `0x02` or `0x03` (a compressed P-256
  point);
- every encoded operation fits within `MAX_OP_BYTES` (30 KiB), so a full
  `MAX_PAGE` (1,024) page fits comfortably inside `tape-network`'s 32 MiB
  message limit.

A payload that cannot be decoded at all ("Encoding" below) is a different
failure: the whole request is answered with `BadRequest`.

#### Messages

Protocol identifier: **`tape.replication/1`**. The version changes with any
incompatible change to the messages; a device that does not serve this
identifier answers `NoHandler` (section 7).

One request, one response:

| Request | Response |
|---------|----------|
| `Hello { library }` | `Hello { clock }` |
| `Pull { library, known, limit }` | `Operations { operations, more }`: up to `limit` operations not covered by `known` (`limit` is clamped to 1..=1024), in causal order; `more` when others remain |
| `Push { library, operations, held }` | `Pushed { clock, stopped_at, held }`: the peer's clock after appending; the operation where the page stopped (invalid, or not ready), if it did; the latest operation of each device it held back during this sync, including the `held` it was sent |
| a request for another library, one that cannot be decoded, or a failure of the peer's log | `Error(RemoteError)`: `WrongLibrary { served }` (the library the peer serves), `BadRequest(message)`, `Storage(message)`; messages are informative only, at most 1,024 bytes |

- `library` is the library's global id. A device serves the library it has
  open; a request for another one gets `WrongLibrary`.
- `held` in a `Push` repeats what the peer held back on the previous pages of
  the same sync, so that it also holds back what depends on them. Operations
  held back count as delivered for the rest of the sync (the pull asks for
  `known` plus what it held back; the push moves its idea of the peer's clock
  past them), and are offered again at the next sync.
- Pages hold 1,024 operations by default (`ReplicatorConfig::page_size`,
  clamped to `1..=MAX_PAGE`).

#### Encoding

Binary (`tape_core::ops::wire` and `messages.rs`), nothing compressed. A payload is exactly one message: bytes left after it are an
error. The building blocks:

| Type | Bytes |
|------|-------|
| `u8`, `u16`, `u32`, `u64` | 1, 2, 4, 8 bytes, little-endian |
| `i16` | 2 bytes, two's complement, little-endian |
| `bool` | `u8`: 0 or 1; any other value is an error |
| `option<T>` | `u8` 0 (none), or 1 followed by `T`; any other value is an error |
| `text` | `u16` length in bytes, then that many bytes of valid UTF-8 |
| `op_id` | device `u64`, then sequence `u32` (12 bytes) |
| `clock` | `u16` count, then that many `op_id`s (device, last sequence): devices strictly increasing, no sequence 0 |
| `operations` | `u32` count, then that many operations |
| `blob` | 32 bytes (the content hash) |
| `position` | `u16` length, then that many bytes: at least 8, and when more than 8, the last one is not 0 (section 4, "Positions in a tag") |

Messages start with a tag byte:

| Message | Tag | Then |
|---------|-----|------|
| request `Hello` | 0 | `library: text` |
| request `Pull` | 1 | `library: text`, `known: clock`, `limit: u32` |
| request `Push` | 2 | `library: text`, `operations`, `held: clock` |
| response `Hello` | 0 | `clock` |
| response `Operations` | 1 | `operations`, `more: bool` |
| response `Pushed` | 2 | `clock`, `stopped_at: option<op_id>`, `held: clock` |
| response `Error` | 3 | `u8`: 0 `WrongLibrary` then `served: text`; 1 `BadRequest` then `message: text`; 2 `Storage` then `message: text` |

An operation is its `id: op_id`, its `timestamp: u64`, then a kind byte and
the kind's fields:

| Kind | Byte | Fields |
|------|------|--------|
| `Observed` | 0 | `clock` |
| `RegisterTrack` | 1 | `blob`, `size: u64`, `duration_seconds: u32`, `track_number: option<u32>`, `disc_number: option<u32>`, `year: option<u32>`, `title: text`, `artists: list`, `album: option<text>`, `album_artist: option<text>`, `album_artist_sort_name: option<text>`, `cover: option<(blob, u64)>`, `lyrics: option<text>`, `timed_lyrics: option<bytes>`, `loudness: option<i16>` (hundredths of LUFS) |
| `SetTrackField` | 2 | `track: op_id`, `field: u8`, then the value: `text` for field 0, the artist `list` for 1, `option<text>` for 2, 3 and 8, `option<u32>` for 4 to 6, `option<(blob, u64)>` for 7, `option<i16>` (hundredths of LUFS) for 9 |
| `DeleteTrack` | 3 | `count: u16`, `tracks: op_id[]` (1 to 900, strictly increasing) |
| `RecordPlay` | 4 | `track: op_id`, `seconds: u32` |
| `RecordPlayIntent` | 5 | `source: u8`, then `id: text` for sources 0 and 1, `tag: op_id` for 2 |
| `SetArtistField` | 6 | `artist: text`, `field: u8`, `option<(blob, u64)>` |
| `RegisterTag` | 7 | `name: text`, `image: (blob, u64)` |
| `SetTagField` | 8 | `tag: op_id`, `field: u8`, then the value: `text` for field 0, `option<text>` for 1, `(blob, u64)` for 2 |
| `DeleteTag` | 9 | `tag: op_id` |
| `AddTagToTrack` | 10 | `tag: op_id`, `count: u16`, `(track: op_id, position)[]` (1 to 29, tracks strictly increasing) |
| `MoveTrackInTag` | 11 | `track: op_id`, `tag: op_id`, `position` |
| `RemoveTagFromTrack` | 12 | `tag: op_id`, `count: u16`, `tracks: op_id[]` (1 to 900, strictly increasing) |
| `AddDevice` | 13 | `device: u64`, `key`: 33 bytes, `name: text` |
| `DescribeDevice` | 14 | `device: u64`, `name: text`, `platform: u8` |
| `RemoveDevice` | 15 | `device: u64` |
| `InitializeDiscoverySecret` | 16 | `secret`: 32 bytes |
| `AcquiredFiles` | 17 | `count: u16`, `blobs` (1 to 900, strictly increasing byte order) |
| `ReleasedFiles` | 18 | `count: u16`, `blobs` (same rules) |

An artist list is a `u8` count (0 to 8), then per artist its `text` name and
its `option<text>` sort name.

Track fields: 0 title, 1 artists, 2 album, 3 album artist, 4 track number,
5 disc number, 6 year, 7 cover, 8 album-artist sort name, 9 loudness. Artist fields: 0 image, 1 banner. Tag fields: 0 name,
1 description, 2 image. Play intent sources: 0 album, 1 artist, 2 tag. A
track or a tag is the `op_id` of the
operation that created it. An unknown tag, kind, field or source byte is
an error.
The local `operations` table stores the header columns (`device`, `sequence`,
`timestamp`, `kind`) directly and stores only the kind's encoded payload in
`body`, using the same field encoding (`wire::encode_payload` / `decode_payload`).

The timed lyrics bytes have a `u32` byte-length prefix. The stream starts
with one unit byte (1 = milliseconds, 2 = MPEG audio frame index) followed by
one or more `(timestamp: u32, text)` pairs, ending at the declared length.
The catalog stores the stream without the length prefix.

#### When the requester gives up

It stops with an error, and the next sync starts over, when:

- a pulled page stops (an invalid operation, or one sent before its
  dependencies);
- the peer answers a push with `stopped_at` (it refused one of the
  requester's operations);
- the peer announces more operations (`more`) but sends none;
- a push makes no progress: the requester's idea of the peer's clock,
  merged with the `clock` and the `held` of the answer, did not move.

Every step can be retried, so stopping loses nothing.

#### Guarantees

- **Causal delivery:** an operation is appended only after its whole basis.
  So every log has no gaps per author, and a clock describes a log exactly.
- **No loss, no duplicates:** an operation appended anywhere reaches every
  device that keeps syncing with a connected set of peers, and is appended
  once on each.
- **Log convergence:** two devices that synced, with no new operations in
  between, hold the same set of operations (minus what is held back).
- **Idempotence:** lost responses, duplicated requests, retries and
  concurrent syncs are all safe.
- **Wrong clocks are contained:** an operation dated more than a day ahead
  of the receiver's clock is held back with what depends on it, and
  delivered once the receiver's clock catches up. The requester's report
  lists what it held back and what the peer held back; the peer's app is
  not told (it sees it when it syncs in turn).

Not guaranteed by the exchange: that two devices with the same operations
show the same library. That is the projection's job (section 1), with the rules
of section 4.

### 6. The API, from the app's side

The app does four things: write operations, give the protocol its log, run
the protocol, and decide when to sync and with whom (section 5).

**Writing.** The app never builds an `Operation` itself. It calls
`Catalog::write(kinds)`, which numbers them under this device's id with an
`Author` (`tape_core::ops`), sets their timestamps, writes an `Observed`
first when needed, then applies them to the tables and appends them to the
log in one transaction. `Author` refuses to write while what the device has
seen is more than a day ahead of its clock (section 2, "The timestamp").

**The log.** The protocol reaches storage only through this trait; the app
implements it on the catalog (`tape_app::CatalogLog`), and tests use
`MemoryLog`. (Traits are shown here with `async fn`; the code returns
`impl Future + Send`.)

```rust
pub trait OpLog: Send + Sync + 'static {
    /// The last sequence this log holds from each device.
    async fn clock(&self) -> Result<Clock, LogError>;
    /// Up to `limit` operations not covered by `known`, in causal order.
    async fn missing_from(&self, known: &Clock, limit: usize) -> Result<Page, LogError>;
    /// Append operations received from a peer, in the given causal order,
    /// skipping those already present.
    async fn append(&self, operations: Vec<Operation>) -> Result<(), LogError>;
}
```

Its contract: `append` is atomic and skips operations already present (two
syncs at the same time may deliver the same ones); `missing_from` returns
operations in causal order (the order they were appended in is one). The
protocol only ever appends causally ready operations, so the log has no gaps.

**Running the protocol.** One `Replicator` per open library:

```rust
impl<L: OpLog, N: Network> Replicator<L, N> {
    pub fn new(library: LibraryId, log: Arc<L>, network: Arc<N>) -> Self;
    /// Answer peers' requests, until the task is aborted.
    pub fn start_server(self: &Arc<Self>) -> JoinHandle<()>;
    /// One sync with one peer: pull, then push.
    pub async fn sync_with(&self, peer: &PeerId) -> Result<SyncReport, ReplicationError>;
    /// Sync with every peer the network reports, one after the other.
    pub fn sync_all(self: &Arc<Self>) -> mpsc::UnboundedReceiver<SyncEvent>;
    /// Each peer's sync, for whoever shows it.
    pub fn activity(&self) -> watch::Receiver<Activity>;
}
```

- `SyncReport`: operations pulled and pushed, and what each side held back
  (`held`, `held_by_peer`; not empty means a clock is wrong, and the app
  tells the user).
- `ReplicationError`: `Network` (unreachable, timeout, not served), `Log`,
  `Remote` (the peer's `RemoteError`), `Protocol` (the peer broke the
  protocol), `Interrupted` (the sync was dropped: a timeout, the library
  closed).
- `Activity`: for each peer, the sync running (operations received and to
  receive, sent and to send; the totals come from the clocks at the start)
  and how the last one ended, with its date. It only covers the syncs this
  device starts: a peer syncing with this device does not appear.
- For tests: `with_config` (page size), `with_wall_clock` (this device's
  clock), and `handle(request)`, the server side without a network.

### 7. What the protocol needs from the network

The protocol does not open sockets. It needs a network that moves opaque
payloads between authenticated peers, tagged with a protocol identifier so
that several protocols share one connection (`tape-network`):

```rust
pub trait Network: Send + Sync + 'static {
    /// This device's id.
    fn local_peer(&self) -> &PeerId;
    /// The peers currently reachable, kept up to date.
    fn peers(&self) -> watch::Receiver<BTreeSet<PeerId>>;
    /// Send one request and wait for its response.
    async fn request(&self, peer: &PeerId, protocol: Protocol, payload: Vec<u8>)
        -> Result<Vec<u8>, NetworkError>;
    /// Check that a peer is reachable and measure the round trip.
    async fn ping(&self, peer: &PeerId) -> Result<Duration, NetworkError>;
    /// Receive the requests for `protocol` (registering again replaces the
    /// previous listener).
    fn listen(&self, protocol: Protocol) -> mpsc::Receiver<Incoming>;
}
```

An `Incoming` carries the sender (`from()`), the payload, and `respond()`;
dropping it unanswered makes the requester see a timeout.

What the protocol relies on:

- **Authentication is the network's.** `Incoming::from()` is a verified
  peer id, never a claim, and requests from devices that are not trusted
  never reach a listener. The protocol checks nothing itself.
- **Nothing more than request and response.** A request may be lost,
  duplicated, or time out after the peer acted on it; the exchange is
  idempotent for that reason (section 5). `NetworkError` says which:
  `Unreachable` (not reached, the request was not delivered), `Timeout` (no
  response; the peer may have acted), `NoHandler` (the peer does not serve
  this protocol).
- Replication uses `listen`, `request`, and `peers` (only in `sync_all`).
  `ping` and `local_peer` are for other callers and tests.

Two implementations: `sim`, in memory, with partitions and lost or
duplicated messages, for the protocol's tests; and `LanNetwork`, TLS over
TCP on the local network, where a peer id is the hash of its device key and
`peers()` lists the peers with an open authenticated connection
([0004](0004-network-and-pairing.md)). A peer can stay in that list for a
while after it stops being trusted (removed from the library); its requests
are refused all the same, since trust is checked on each one.

## Alternatives considered

- **A version vector in every operation**, saying what its author had seen.
  Simple, but every operation grows with the number of devices. An
  `Observed` written at most once per sync carries the same information
  (section 2).
- **Event sourcing all the way**, views computed from the log on demand.
  Simplest to reason about, too slow for large libraries.
- **An in-memory model as the read model**, as `tape-catalog-model` does for
  tests. Requires loading the whole library at startup and duplicates what SQL
  already does well (sorting, filtering, pagination).
- **Replicating table rows**, last writer wins per row. Loses intent: a tag
  removal cannot tell which concurrent additions it saw, so concurrent edits
  silently overwrite each other.
- **Telling peers about changes** (a notification, or a peer pushing
  without being asked), next to the sync. A second path to get right. The
  requester-driven sync already delivers a local change about half a second
  later to every reachable member when no round is running (section 5), and
  catches up whoever was away.
- **JSON messages**: larger, and number types are not exact. The binary
  encoding has fixed-size fields and is short to write.
- **Signing operations**: see "Known limits".
- **Which device has which file outside the log**: a table filled from the storage,
  and a separate route asking each peer what it has. A second path to get right,
  and a device would only know about the peers it has reached.
- **The order of a tag**, other ways than positions:
  - *An index numbered by each device as additions arrive* (auto-increment per
    tag): two devices that append offline number each other's tracks in
    opposite orders, for good.
  - *A position column in `track_tag_associations`*: that table has one row
    per device that tagged the track, and a removal deletes only some of
    them. Which row holds the position, and what survives a partial removal,
    would depend on arrival order.
  - *The whole order rewritten by each change* (one operation with the
    list of tracks, newest wins): each move sends the whole list to every
    device, a concurrent reorder is lost entirely, and tracks added since
    need an order of their own.
  - *Integer positions*: moving tracks one after the other into the same
    gap uses one bit each, so a 64-bit integer runs out after about 30
    such moves and the app must renumber neighbours, which two devices may
    do concurrently and interleave. Listing a tag costs the same with byte
    strings: it reads an index in order and compares nothing.
  - *A sequence CRDT* (each track placed after another): moving a track
    would drag the tracks placed after it; more than a playlist needs.

## Not done yet

- Renaming the library.
- Switching the open library. The switch will wait for the writes to the log in
  progress. A file that finishes afterwards is reported when its library next
  opens (`AcquiredFiles`).
- A command to sync now (the user waits up to 30 seconds for a member that
  was not reachable), and the date of the last sync with each member kept
  across restarts (it is in memory only).

## Known limits

- **No authentication of operations.** Every device of a library belongs to
  the user or someone close, and any device may already do anything (there
  are no permissions), so a device has no reason to forge another's
  operations. Only paired devices are served; operations are not signed.
- **Members are not checked against bad operations.** An operation is only
  checked on its own (section 3, "Processing a received page"), never
  against what its author had seen. An operation naming a track or tag its
  author had not received, or naming a tag as a track, can only come from a
  broken or hostile member, and devices may then disagree. A writer names
  only what its own catalog holds, so the app does not produce them.
- **Devices are never retired.** `Observed` lists every other device that
  ever wrote, which is fine for years of normal use. Compaction is not planned.
  If it ever is, the member list (`devices`) makes it possible: a removed
  device can be left out of clocks once the latest `Observed` of every
  current member covers its last operation. Not before: a member that has
  not received its operations yet could receive an operation depending on
  them (renaming a tag it created) before them.
- **File reports stay in the log for good.** 50,000 tracks held by 3 devices are
  150,000 reports. In full lists that is about 167 operations of at most 28.8 KB,
  about 4.8 MB (32 bytes per report); reported one file at a time (a download
  finishing) a report costs 55 bytes, about 8 MB. A device joining the library
  receives them, and each deletion followed by a new download adds a report and
  a release (estimated from the encoding, not measured).
- **A backup restored on the same machine keeps its device id.** If the
  device wrote and synced operations after the backup, and writes again
  before syncing, its new operations reuse sequence numbers its peers
  already have. They are skipped as duplicates (an operation whose id is
  known is not compared), and devices diverge silently. Syncing before
  writing avoids it: the device gets its own operations back first.

## Implementation

- `tape_core::ops`: the operations, clocks, the writing side (`Author`), the
  receiving side (`readiness`, `Bases`), the binary encoding (`wire`) and
  how positions in a tag are picked (`position`).
- `crates/data/catalog-model`: the rules of section 4 in memory, the
  reference (test-only).
- `crates/data/catalog`: the rules in SQL, all in `src/projection.rs`, the
  only code that writes the projected tables. `tests/model.rs` checks on
  random histories that it always shows what the model shows, and that
  rebuilding the tables from the log gives the same tables.
- `crates/net/replication`: the exchange (`Replicator`, `OpLog`, messages,
  `select_ready` for what a page lets through). Tested:
  - `src/causal/tests.rs`, `src/messages/tests.rs`: page selection, message round trips;
  - `tests/sync.rs`: both directions, a relayed removal, paging, a wrong
    library, duplicated requests, concurrent syncs, `sync_all`, pushes that
    are not causally ready, a device whose clock is ten days ahead,
    malformed requests;
  - `tests/simulation.rs`: 300 seeds × 200 steps on 4 devices, with
    partitions, lost requests and responses, duplicated requests and
    concurrent syncs; each final log is checked to have every operation
    after its whole basis, independently of the readiness rule (rerun one
    seed with `SIM_SEED=<n> cargo test -p tape-replication --test simulation`);
  - `tests/lan.rs`: two devices pair and replicate over the real network.
- `crates/net/network`: the `Network` trait and the simulation (`sim`);
  `LanNetwork` is described in [0004](0004-network-and-pairing.md).
- `crates/app/src/devices/sync.rs` and `devices/replication.rs`: the adapter `CatalogLog`
  (section 6), who to sync with and when (section 5).
- `crates/app/src/files/arrivals.rs`: the one place that writes `AcquiredFiles`,
  and the imported tracks' `RegisterTrack`.
  `ReleasedFiles` is written by `files::cleanup::delete_files`
  (`FileCommand::DeleteFiles`, section 4).
- `crates/app/src/playback/mod.rs`: the one place that writes
  `RecordPlayIntent`; the source is taken in `PlaybackRequest::capture`.

Known differences between this record and the code:

- Views and the UI identify tracks and tags by strings: a track created by
  `laptop/42` is `"<laptop as 16 hex digits>-42"` (`tape_core::TrackId`).

## Consequences

- This record is the protocol's specification: a change to an operation, a
  message or one of the two APIs changes it in the same commit, and an
  incompatible change to the messages bumps the protocol identifier.
- A new kind of operation is added to section 4 with what it does to the
  tables, to the reference model first, then to the SQL projection (section 1).
- The protocol crate depends on neither SQLite nor sockets
  ([0002](0002-crate-layout.md)): `tape-replication` reaches the catalog only
  through the `OpLog` trait, and is tested with the simulated network and the
  in-memory log.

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

- **Device id:** the id a device writes its operations under *in this
  library*: 64 random bits, drawn when the device becomes a member (it
  creates the library, or is paired into it), never derived from anything.
  A device has two identities that must not be confused:
  - its **key** (P-256), one per device, for every library: it proves who a
    peer is on the network (ADR 0004);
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
  edit and drag everyone's timestamps forward. To contain it, a device does
  not apply an operation dated more than a day ahead of its own clock: it
  holds it back, with everything that depends on it (the author's later
  operations, and those of devices that accepted it), as if it had not
  received it yet. The sync reports it on both sides, and the app tells the
  user that the clock of that device looks wrong and that its changes are
  ignored. Nothing is lost: the operation is applied once the receiver's
  clock reaches its date minus a day. Devices may disagree for a while on
  what they hold back (their clocks differ), never on what they applied.
- A device whose clock is fixed after writing such operations stays stuck:
  its later operations depend on them, and it refuses to write when what it
  has seen is more than a day ahead of its clock. The user resets it (it
  re-syncs under a new device id and loses the changes it made meanwhile).
  The same refusal stops a device whose clock fell behind (reset to 1970)
  from writing until its clock is fixed.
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
tags            id, name, name_version,
                display_name                          name, or "name - 1" if taken
track_tag_associations
                track_id, tag_id, device, last_add    one row per device that tagged it
observed        author, device, sequence              each author's latest Observed clock
devices         id, key, name, name_version, removed  every membership ever added
discovery_secret secret, secret_version              one row at most
```

Views, computed from `tracks` when read, never written:

```text
albums          grouped by (album, album artist, or the track artist when
                there is none); year = the earliest year among its tracks,
                cover = that of its first track (disc, then number) with one
artists         everyone named as a track's artist or album artist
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

Albums and artists are not replicated: they are groupings of tracks. Their
ids are made from the fields that group them (`album:["<album artist>","<album>"]`,
`artist:<name>`), so two devices give the same album the same id.

`devices` also says which membership is this copy's own (`local`, not
replicated): the device id this copy writes its operations under.

The members, the rows not `removed`, are who may sync this library: a device accepts connections
only from members of its libraries ([ADR 0004](decisions/0004-network-and-pairing.md)).
Being in this table is not needed to write operations: an operation is
applied whoever its author is, since every device of a library is trusted
alike (see "Decided limitations").

`discovery_secret` holds the secret members recognize each other with on a
local network ([ADR 0004](decisions/0004-network-and-pairing.md),
"Finding members again"). It is in a table like the rest so that it can be
read, and debugged, without decoding the log.

## The operations

### `RegisterTrack`: a track was imported

Emitted once per imported audio file. Fields: blob id and size, duration,
title, artist, album, album artist, track and disc number, year.

- Inserts a `tracks` row whose id is this operation's id. Every editable field
  starts with this operation's version, so any later edit wins over it.
- The same file imported twice (on two devices offline, or after deleting its
  track) gives two different tracks pointing to the same blob. A re-imported
  track starts with no tags and no listens.

### `SetTrackField` / `ClearTrackField`: a field of a track changed

Fields: track id, which field (`u8`), and for `SetTrackField` the new value:
a `String` for title, artist, album, album artist; an integer for numbers
and year; a blob id and size for the cover art. One operation per field,
since each field has its own version. `ClearTrackField` empties a field;
title and artist cannot be cleared.

- `UPDATE tracks SET field = ?, field_version = ? WHERE id = ? AND ? > field_version`
  (`NULL` for a clear). The cover is stored in two columns (`cover_blob_id`,
  `cover_size`) under one version, `cover_version`.
- The user edits fields; the import sets the cover when it finds artwork in
  the file. The image itself is a blob, stored and fetched like audio files.
- Editing an album (renaming it, setting "Various Artists" as album artist to
  group a compilation) is one operation per track of the album.
- Ignored if the track was deleted.

### `DeleteTrack`: the user deleted a track

Fields: track id.

- Deletes the `tracks` row and its `track_tag_associations` rows.
  Operations on that track that arrive later (edits, tags, listens made
  concurrently on another device) change nothing.
- Deletes no file: whether the blob can go is the app's decision
  ([ADR 0003](decisions/0003-device-storage.md)).

### `RecordListen` / `RecordListeningTime`: a track was played

Emitted by the app from what the player reports. Fields: track id, a count
or a number of seconds.

**What counts as a listen.** The unit is a *play*: one occurrence of a
track that started playing (the player's `Started`) until another track
starts or playback stops. A track skipped through without starting is not
a play. Starting the track playing over (a click on it, "previous" after
3 seconds, `Repeat::One` looping) ends its play and begins a new one, so
the same track heard twice in a row is two plays; any other seek stays
within the play.

- **Heard time** of a play: the time it actually played, paused time
  excluded. A seek does not count as heard: jumping to the end of a track
  hears nothing.
- **A play is a listen** once its heard time reaches half the track's
  duration or 4 minutes, whichever is shorter (the rule Last.fm uses,
  without its 30-second minimum: a 20-second interlude counts after 10
  seconds). A track whose duration is unknown counts after 4 minutes. A
  play counts at most one listen.
- **Listening time** is the heard time of every play, listens or not.

**When they are written.** Not while playing: each one is an operation sent
to every device. When a play ends, the app writes one `RecordListen`
(count 1) if it was a listen and one `RecordListeningTime` with its heard
time in whole seconds, if any. It writes them early when playback pauses,
so a listen is not lost if the app is killed while paused; the play then
goes on counting from there, and still counts at most one listen. What is
heard when the app is killed while playing is lost. A normal library close
or app quit instead ends the current play like Stop and flushes it. The app
drains queued catalog writes while the library is still open, before aborting
session tasks. Concurrent close callers share one drain-then-abort operation.
Waiting for in-flight playback commands and draining the writer share one
three-second deadline (a library being replaced when the app quits shares it
too); what is stuck past it is logged and shutdown continues, so writes still
pending then may be lost.

**What they do to the tables.**

- `UPDATE tracks SET listen_count = listen_count + ?` (or
  `listening_seconds`). Order does not matter for additions, and each
  operation is applied once per device.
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

- Deletes the `tags` row and its `track_tag_associations` rows. The
  deletion wins over everything done to the tag concurrently: later
  operations that target it (tag, untag, rename, delete
  again) change nothing and do not fail.

### `AddTagToTrack`: the user tagged a track

Fields: track id, tag id.

- Sets `last_add` to this operation's sequence in the row
  `(track, tag, author device)` of `track_tag_associations`, creating it
  if needed.
  Ignored if the track or the tag was deleted.

### `RemoveTagFromTrack`: the user untagged a track

Fields: track id, tag id.

- Cancels the additions its author had seen: for each row of `(track, tag)`
  in `track_tag_associations`, delete it if the remover's basis covers
  `last_add` (that device's latest addition). If that device tagged the track again
  after what the remover saw, the row stays, and so does the tag: the user who
  removed it had never seen that addition.
- The remover's basis is read from the `observed` table (its latest
  `Observed`), plus its own operations.

### `AddDevice`: a device joined the library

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

- Inserts the `devices` row `(id, key, name)` with `name_version` = this
  operation's version. If the row exists (the same membership written by
  the joiner and by the member that paired it), only the name is updated,
  if the version is higher.
- A removed membership stays removed: the row keeps saying `removed`. Its
  name still follows the versions, though nobody sees it, so that every
  device ends with the same row whatever order the operations came in.
- A key may have several rows: a device removed and paired again has its
  old id `removed` and a new one. The member that
  pairs a device whose key already has rows writes `RemoveDevice` for each
  old id in the same batch (without a new discovery secret, see
  `RemoveDevice`), so that one key has one member row, except
  after two concurrent pairings of the same device, which both stay (the
  same device listed twice; removing one leaves the other).

**Trust**: a key may sync the library if and only if it has a row in
`devices` that is not `removed`. Removing a device id removes the key's trust unless another
row of the key remains.

### `RenameDevice`: the user renamed a device

Fields: device id, new name.

- `UPDATE devices SET name = ?, name_version = ? WHERE id = ? AND ? > name_version`,
  also on a removed membership, where it changes nothing visible (see
  `AddDevice`).

### `RemoveDevice`: a device was removed from the library

Fields: device id. Written by any member ("this phone was lost"), by the
device itself to leave the library, or by the member that pairs a device
again (see `AddDevice`).

- Marks the `devices` row `removed`; the row stays. It exists: whoever
  removed the device had applied its `AddDevice`, so the receiver has too
  (causal delivery). The removal wins over everything concurrent: a later
  `AddDevice` or `RenameDevice` for that id does not make it a member
  again (only its hidden name still follows the versions, see `AddDevice`).
  It removes a membership, not
  a key: the device may be paired again, and becomes a member under a new
  device id.
- It takes effect as it propagates: it stops direct syncing with the
  removed key, member by member, as each learns it. A member that has not
  received it yet still syncs with the removed device. The removed device
  keeps its copy of the library; it can no longer sync it with those that
  know.
- Removal does not filter operations: every operation of the removed
  device id is applied like any other wherever it arrives, also when a
  member that still synced with the device relays it later. Paired again,
  the device replaces its copy with the library as a member has it, and
  later receives what other members relay, its own old operations
  included (under its old id: nothing collides). Only what it wrote that
  never left its old copy is lost.
- The member that removes a device writes a `SetDiscoverySecret` with a new
  secret right after it, so that the removed device no longer recognizes
  the members' announcements. Not when it pairs the same device again
  (`AddDevice`): the old id goes, but the key stays a member, and there is
  nobody to hide from.

### `SetDiscoverySecret`: the library's discovery secret changed

Fields: the secret, 32 random bytes (from the operating system's secure
generator). Written by the device that creates the library, right after its
`AddDevice`, and by a member each time it removes a device.

- Last writer wins: inserts the single `discovery_secret` row, or replaces it
  if this operation's version is higher than `secret_version`.
- The secret only lets members recognize each other's announcements on a
  local network without anyone else being able to follow a device from one
  network to another. It grants no access: connections still prove device
  keys, and only members are served. It travels in the log, hence only to
  members, and a device removed before a rotation never receives the new
  one.
- Until the rotation reaches every member, some announce with the old secret
  and others listen for the new one; they find each other again through
  their remembered addresses, or once the rotation has propagated.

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

## Decided limitations

- **No authentication of operations.** Every device of a library belongs to
  the user or someone close, and any device may already do anything (there
  are no permissions), so a device has no reason to forge another's
  operations. Only paired devices are served; operations are not signed.
- **Devices are never retired.** `Observed` lists every device that ever
  wrote, which is fine for years of normal use. Compaction is not planned.
  If it ever is, the member list (`devices`) makes it possible: a removed
  device can be left out of clocks once the latest `Observed` of every
  current member covers its last operation. Not before: a member that has
  not received its operations yet could receive an operation depending on
  them (renaming a tag it created) before them.

- **A backup restored on the same machine keeps its device id.** If the
  device wrote and synced operations after the backup, and writes again
  before syncing, its new operations reuse sequence numbers its peers
  already have. They are skipped as duplicates (an operation whose id is
  known is not compared), and devices diverge silently. Syncing before
  writing avoids it: the device gets its own operations back first.

## Where this is implemented

- `tape_core::ops`: the operations, clocks, the writing side (`Author`), the
  receiving side (`readiness`, `Bases`) and the binary encoding.
- `crates/data/catalog-model`: the rules of this document in memory, the
  reference (test-only).
- `crates/data/catalog`: the rules in SQL, all in `src/projection.rs`, the
  only code that writes the projected tables. `tests/model.rs` checks on random histories that it
  always shows what the model shows, and that rebuilding the tables from the
  log gives the same tables.
- `crates/net/replication`: the protocol that exchanges operations.

Known differences:

- Views and the UI identify tracks and tags by strings: a track created by
  `laptop/42` is `"<laptop as 16 hex digits>-42"` (`tape_core::TrackId`).

# 0001. SQL tables are the read model, the operation log is the replicated truth

- Status: Accepted
- Date: 2026-10-31

## Context

A library is shared between devices. Every device can edit it while offline
(import tracks, tag, rename, record listens), and devices reconcile when they
can reach each other.

Two needs pull in different directions:

- **Replication** needs a history of *what happened*: small, idempotent
  operations that can be exchanged in any order and merged without conflicts.
- **The UI** needs the *current state*, fast: track lists of tens of thousands
  of rows, sorted, filtered by tags and text, paginated. These views are served
  by scanning SQL tables (and, where it helps, Turso materialized views).
  Rebuilding them from an operation log on every query, or keeping a full
  in-memory model, is too slow and too memory-hungry, especially on mobile.

## Decision

Each library database holds two representations of the same data, with
distinct roles:

1. **The operation log (`operations` table) is the source of truth.** It is
   append-only, it is the only thing the replication protocol exchanges, and
   the UI never queries it.
2. **The business tables (`tracks`, `tags`, `track_tag_associations`,
   `devices`, ...) are the read model.** They are a projection of the log, maintained
   incrementally as operations are applied, by one module
   (`crates/data/catalog/src/projection.rs`), and they are what views scan.
   What is computed from these tables (albums, artists) is a view, never
   written to directly; views become materialized views once the database
   supports them.

The replication protocol is message/operation based and knows nothing about
the tables (see [0002](0002-crate-layout.md): `tape-replication` reaches the
catalog only through the `OpLog` trait).

## Alternatives considered

- **Event sourcing all the way:** views computed from the log on demand.
  Simplest to reason about, too slow for large libraries.
- **An in-memory model as the read model** (keeping the whole library in memory, as `tape-catalog-model` does for tests).
  Requires loading the whole library at startup and duplicates what SQL
  already does well (sorting, filtering, pagination).
- **Replicating table rows** (row-level sync, last-writer-wins per row).
  Loses intent: a tag removal cannot tell which concurrent additions it saw,
  so concurrent edits silently overwrite each other.

## Consequences

These rules follow from the decision and must hold in the code. Each one
should be backed by a test that links back to this record. The list of
operations and how each one is written into the tables is in
[`docs/operations.md`](../operations.md).

### 1. The projection depends on the *set* of operations, not on arrival order

Two devices that have applied the same operations, in any causal order, must
end up with identical business tables. Operations are delivered in causal
order (the replication protocol guarantees it), but *concurrent* operations
can arrive in either order, so every projection rule must commute for
concurrent operations. Concretely, the merge rules live in the schema and the
SQL:

| Data | Rule | What the SQL must do |
|------|------|----------------------|
| Tag on a track (add / remove) | Observed-remove set: a removal only cancels the additions it had observed | Store, for each `(track, tag)`, the latest addition of each device; a removal deletes the ones its author had seen, the link is live while at least one remains. A plain `DELETE` of the link is wrong. |
| Each editable track field (title, artist, album, numbers, year, cover), tag name | Last writer wins, with a deterministic tie-break, per field | Store a version next to each value and update only `WHERE new_version > version`. Updating in arrival order is wrong. The version is `(timestamp, author device id)`, where the timestamp is a hybrid clock set by the author: its wall clock, or one more than the highest timestamp it has seen if that is larger (see [`docs/operations.md`](../operations.md)). Concurrent edits are decided by real time when clocks are right, and an edit always wins over what its author had seen even when they are not. Values that only make sense together (a cover's blob id and size) share one version. |
| Listen count, listening time | Counter | `+=` is correct: operation ids guarantee each operation is applied exactly once. |
| Deleting a tag vs. a concurrent use of it (tagging a track with it, renaming it, untagging, deleting it again) | Delete wins: a deleted tag stays deleted | Delete its row. Operations that target it stay in the log, find no row and change nothing, and never fail: arriving in a causal order, they come after the tag's creation, so a missing row means deleted. |
| Deleting a track vs. a concurrent use of it (edit, tag, listen) | Delete wins | Same as tags, and later operations on that track id change nothing. Importing the file again creates a *new* track: no tags, no listens (iTunes does the same). |
| Two tags with the same name (created or renamed concurrently) | Both are kept; the one with the higher version is shown as "jazz - 1" (a third "jazz - 2", and so on; see [`docs/operations.md`](../operations.md)) | The displayed name is computed from the set of live tags, so it does not depend on which creation arrived first. No operation is emitted to rename it. |
| The same audio file imported on two devices | Two tracks | Each import creates its own track; both point to the same blob, which a device stores once ([0003](0003-device-storage.md)). The user deletes the duplicate. |

**Ids.** A track or a tag is identified by the id of the operation that
created it, `(device, sequence)`: an integer incremented by each device, so
ids are unique without devices talking to each other. A single incremental
integer would not be: two devices offline would both create track 57.

**Albums and artists are not replicated entities.** They are computed from
the fields of the tracks (album title, album artist, artist): views over
`tracks`, whose ids are made from those fields. Editing an album or grouping a
compilation is one track edit per track of the album. A track imported
concurrently with such an edit keeps the old values; that is visible and the
user can edit it.

Applying an operation, appending it to the log and advancing the clock happen
in one transaction, so a crash cannot apply an operation twice.

Device identity: a device id must never write two different operations with
the same sequence number. So a device id is drawn at random each time a
device becomes a member of a library, and never reused: a device removed
and paired again, or reset, writes under a new one. A device keeps a
fingerprint of its machine next to its key and draws a new key when its
data turns up on another machine (copied or restored there), which makes it
a member of nothing until it is paired again. See
[`docs/operations.md`](../operations.md) for the remaining case, a backup
restored on the same machine.

Not decided yet: the order of tracks in a playlist. Unordered playlists are
tags.

Both divergences found in the first SQL projection (a removal relayed by a
third device cancelling a tag it never saw, and concurrent renames ending up
swapped between devices) are fixed: the projection was rewritten from these
rules and is checked against the reference model on random histories
(`crates/data/catalog/tests/model.rs`).

### 2. The tables can be rebuilt from the log

Replaying the whole log into empty tables must produce the same tables as the
incremental path. This is how schema migrations and corruption are handled,
and it is a cheap test: *rebuild == incremental*.

### 3. A second, in-memory implementation of the rules checks the SQL

The merge rules above are hard to check by reading SQL, and a bug in them is
silent: two devices just show different libraries and nobody notices. So the
same rules are written a second time, as a small in-memory model made of maps
and sets (the `tape-catalog-model` crate), where they are short and easy to read.

Tests then compare the two: generate random histories of operations
(several devices, concurrent edits, random delivery orders), apply each
history both to the SQL tables and to the model, and check that both give the
same library. Any difference is a bug in one of them.

The model exists only for these tests: the app never uses it to show
anything. When a rule changes, it changes in the model first, then in the
SQL.

Code that only runs in tests is not compiled into the shipped app: it lives
behind `#[cfg(test)]`, or in a crate that only appears in
`[dev-dependencies]`. `tape-catalog-model` is such a crate: nothing but
tests depends on it.

### 4. Library tables never mention files

A library database describes music, not where a device stores it. Tracks and
cover art refer to audio and image content by blob id (the hash of the file).
Which files a device holds, and where, is the business of the device's
storage, shared by all its libraries ([0003](0003-device-storage.md)).
Consequences:

- replicated operations carry no paths: `RegisterTrack.source` (which can hold
  a local file path) is removed;
- whether a track is playable here, downloadable from a peer, or missing is
  computed by asking the storage, never stored in the library tables;
- the only columns that may differ between devices are local preferences
  (`tags.last_used`, `tags.sort_by`), bookkeeping timestamps
  (`created_at_ms`, `updated_at_ms`) and which membership is the device's
  own (`devices.local`). They are excluded from convergence checks. Any new
  one is added to this list.

### 5. Bootstrapping a device copies a consistent snapshot

A new device may start from a copy of another device's database file instead
of replaying the log. The copy must contain the tables, the log and the clock
from one consistent point in time, so that the new device continues
replication from exactly that clock. The copy's own membership is not the
new device's: it becomes a member under a device id of its own, which is
the one marked `local`.

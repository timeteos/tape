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
2. **The business tables (`tracks`, `tags`, `track_tags`, `albums`,
   `artists`, ...) are the read model.** They are a projection of the log,
   maintained incrementally as operations are applied, and they are what views
   scan. Materialized views are derived from these tables and never written
   to directly.

The replication protocol is message/operation based and knows nothing about
the tables (see [0002](0002-crate-layout.md): `tape-replication` reaches the
catalog only through the `OpLog` trait).

## Alternatives considered

- **Event sourcing all the way:** views computed from the log on demand.
  Simplest to reason about, too slow for large libraries.
- **An in-memory model as the read model** (`tape_core::CatalogState`).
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
| Tag on a track (add / remove) | Observed-remove set: a removal only cancels the additions it had observed | Store each add operation behind a `(track, tag)` link; a removal deletes the adds it cites, the link is live while at least one add remains. A plain `DELETE` of the link is wrong. |
| Tag name, track title, cover art | Last writer wins, with a deterministic tie-break | Store a version next to the value and update only `WHERE new_version > version`. Updating in arrival order is wrong. The version is `(weight of the operation's basis, author device id)`: it needs no new field and it orders every operation after everything its author had seen. |
| Listen count, listening time | Counter | `+=` is correct: operation ids guarantee each operation is applied exactly once. |
| Deleting a tag vs. a concurrent use of it (tagging a track with it, renaming it, untagging, deleting it again) | Delete wins: a deleted tag stays deleted | Keep a tombstone for the deleted tag id. Operations that target a tombstoned tag stay in the log but change no table, and never fail. Creating a tag with the same name later creates a new tag id. |
| The same audio file imported on two devices | Registrations merge; edits beat registrations | The track id is the hash of the audio file, so both devices emit a `RegisterTrack` for the *same* track id, concurrently, possibly with different metadata (another importer version). Whichever arrives second must not reset what the other device did meanwhile (a renamed title, tags, listens, cover art). Registration values get the lowest versions, `(0, author device id, sequence)`; any edit of the track has a higher one, because the edit's basis contains a registration. Tags, counters and cover art are never written by a registration. |
| Album and artist rows shared by several tracks | Same as registrations; visible while used | `RegisterTrack` creates them as a side effect, and several registrations (of different tracks) write the same album title or year. These fields follow the registration rule above. An album or artist is shown while at least one track refers to it; deciding that is a query, not a `DELETE` triggered by the last track. |

Each independently editable field has its own version: a cover change must
not block a concurrent title change. Values that only make sense together
(a cover's blob id and size) share one.

Applying an operation, appending it to the log and advancing the clock happen
in one transaction, so a crash cannot apply an operation twice.

Not decided yet (each needs a rule in this table before the operation exists):

- **Two tags with the same name.** Two devices offline both create "jazz".
  Tag ids are random today, so the library ends up with two "jazz" tags.
  Either that is accepted (the user merges them), or tag ids become the hash
  of the normalized name so both creations are the same tag (but then a
  deleted name can never be created again, since its tombstone is permanent).
- **Deleting a track.** Delete must win over concurrent edits, and the track
  id is the hash of the file: importing the same file again after a deletion
  produces the same id. Re-importing then needs an explicit "restore" that
  saw the deletion, otherwise old offline edits would bring the track back.
- **Album and artist edits, compilations.** Album ids are hashes of
  `(artist, album title)`, so a compilation with many artists splits into
  several albums, and renaming an album would change its id. Fixing either
  means giving albums an identity that does not come from their names.
- **Playlists or any ordered list.** Positions need a dedicated ordered-list
  structure; indexes shift under concurrent inserts.

Device identity: a device id must never write two different operations with
the same sequence number. A device restored from a backup or cloned onto a
new phone takes a new device id. Receiving an id already known with a
different content is corruption, not a duplicate.

Known violations at the time of writing (both reproduced by tests):

- a removal relayed by a third device is applied before the addition it
  cancels, so the tag reappears on that device only (fixed on the protocol
  side by causal delivery);
- two concurrent renames of the same tag end up swapped between two devices
  (the SQL updates in arrival order instead of comparing versions).

### 2. The tables can be rebuilt from the log

Replaying the whole log into empty tables must produce the same tables as the
incremental path. This is how schema migrations and corruption are handled,
and it is a cheap test: *rebuild == incremental*.

### 3. A second, in-memory implementation of the rules checks the SQL

The merge rules above are hard to check by reading SQL, and a bug in them is
silent: two devices just show different libraries and nobody notices. So the
same rules are written a second time, as a small in-memory model made of maps
and sets (`tape_core::CatalogState`), where they are short and easy to read.

Tests then compare the two: generate random histories of operations
(several devices, concurrent edits, random delivery orders), apply each
history both to the SQL tables and to the model, and check that both give the
same library. Any difference is a bug in one of them.

The model exists only for these tests: the app never uses it to show
anything. When a rule changes, it changes in the model first, then in the
SQL.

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
  (`tags.last_used`, `tags.sort_by`) and bookkeeping timestamps
  (`created_at_ms`, `updated_at_ms`). They are excluded from convergence
  checks. Any new one is added to this list.

### 5. Bootstrapping a device copies a consistent snapshot

A new device may start from a copy of another device's database file instead
of replaying the log. The copy must contain the tables, the log and the clock
from one consistent point in time, so that the new device continues
replication from exactly that clock.

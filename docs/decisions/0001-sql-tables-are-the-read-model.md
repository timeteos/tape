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
should be backed by a test that links back to this record.

### 1. The projection depends on the *set* of operations, not on arrival order

Two devices that have applied the same operations, in any causal order, must
end up with identical business tables. Operations are delivered in causal
order (the replication protocol guarantees it), but *concurrent* operations
can arrive in either order, so every projection rule must commute for
concurrent operations. Concretely, the merge rules live in the schema and the
SQL:

| Data | Rule | What the SQL must do |
|------|------|----------------------|
| Tag on a track (add / remove) | Observed-remove set: a removal only cancels the additions it had observed | Store the add operations behind each `(track, tag)` link; a removal deletes those adds, the link is live while at least one add remains. A plain `DELETE` is wrong. |
| Tag name, track title, cover art | Last writer wins, with a deterministic tie-break | Store a version (e.g. Lamport counter + device id) next to the value and update only `WHERE excluded.version > version`. Updating in arrival order is wrong. |
| Listen count, listening time | Counter | `+=` is correct: operation ids guarantee each operation is applied exactly once. |
| Deleting a tag vs. a concurrent use of it | To be decided (delete-wins or add-wins) | Must not depend on order, and must not leave dangling rows or fail the apply. |
| Registering an existing track id | To be decided | Must not reset fields edited by other operations. |

Known violations at the time of writing (both reproduced by tests):

- a removal relayed by a third device is applied before the addition it
  cancels, so the tag reappears on that device only;
- two concurrent renames of the same tag end up swapped between two devices.

### 2. The tables can be rebuilt from the log

Replaying the whole log into empty tables must produce the same tables as the
incremental path. This is how schema migrations and corruption are handled,
and it is a cheap test: *rebuild == incremental*.

### 3. `tape_core::CatalogState` is the reference model, not production code

The in-memory model in `tape-core` is the executable specification of the
merge rules. It is used as a test oracle (differential tests: for any
sequence of operations, the SQL projection and the model produce the same
snapshot) and as the target of any formal verification. It must not be used
to serve views, and the SQL projection must not grow rules the model does not
have.

### 4. Local-only columns are explicit

Some columns legitimately differ between devices and are excluded from
convergence checks. They must never be written by replicated operations in a
way other devices rely on:

- `tracks.file_path`, blob cache status (`blob_cache`), download state;
- `tags.last_used`, `tags.sort_by` (local ordering preferences);
- `created_at_ms` / `updated_at_ms` bookkeeping columns (local receipt time);
- `local_device`, `known_peers`, `replication_state`, `devices`.

Any new local-only column is added to this list.

### 5. Bootstrapping a device copies a consistent snapshot

A new device may start from a copy of another device's database file instead
of replaying the log. The copy must contain the tables, the log and the clock
from one consistent point in time, so that the new device continues
replication from exactly that clock.

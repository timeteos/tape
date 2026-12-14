# `tape-tracklist`

The persisted unified tape, head and queue pointer ([ADR 0007](../../../docs/decisions/0007-playback.md)).
`Tracklist::open(path)` restores a Turso database; `new()` creates a disposable one.
The table models are in [src/schema.rs](src/schema.rs). The crate has no catalog or native-player dependency. Track values must support serde.

Internally, one sequence `L` is stored on disk alongside `head` and `queue_end`:
- History: `L[0..head]` (`read_history(range)`, `history_len()`)
- Current: `L[head]` (`current()`, `head()`)
- Queue: `L[head + 1..queue_end]` (`read_queue(range)`, `queue_len()`)
- Next up: `L[queue_end.max(head + 1)..len]` (`read_upcoming(range)`, `upcoming_len()`)

Sources are frozen, indexed by source and ordinal, and written with `source()` in batches
of 4,096 records, one transaction each. `create` replaces the whole list, applying a seeded
Feistel permutation when created in random order (there is no post-creation reshuffle).
`push_with` gives a value the id of its record, and `find_record(id)` finds its position by
that id (values are not indexed). `queue_source` inserts
a source immediately after `head` (`play_next`) or at `queue_end` (`add_to_queue`).

Navigation (`next`, `previous`, `jump`) moves only `head` and never changes the order of
the tracklist. Use `read(range)` or the section readers for bounded reads. `upcoming(n)`
is exactly what `n` calls to `next()` return. `move_entry(from, to, queued)` moves any
non-current entry to any place: into History before the current entry, or after it into
the Queue (`queued`) or Next up, so a move can start a Queue or cross the Queue / Next up
boundary in place. `clear_upcoming()` removes all upcoming entries while retaining history and
current; `clear_queue()` removes only the Queue slice; `clear()` resets everything.

`save_position(ms)` keeps how far into the current entry playback is, outside the edits
(the version stays); `saved_position()` returns it only while that entry is current.
`clear()` forgets it: ids start over.

Structural changes and the head are committed atomically. `take_error()` reports a failed
operation; failed transactions leave the previous state intact. Only requested output
pages and a bounded database cache are resident.

Tests cover navigation and edits, 3,000 random sequences of 60 operations against a vector
model, large paged sources, cross-section moves and reopening persisted state.

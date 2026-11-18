# `tape-tracklist`

The persisted tape, head and added queue ([ADR 0007](../../../docs/decisions/0007-playback.md)).
`Tracklist::open(path)` restores a Turso database; `new()` creates a disposable one.
The table models are in [src/schema.rs](src/schema.rs). The crate has no catalog or native-player dependency. Track values must support serde.

Sources are frozen, indexed by source and ordinal, and written with `source()` in batches
of 128 records. `play_source` replaces the whole list; `queue_source` prepends or appends
a source to the added queue. Both tape and added ordering live on disk. A Feistel
permutation generates random ordering without an in-memory shuffle. Canonical history
before a clicked track stays on disk too.

Use `entries(range)` and `added_entries(range)` for bounded reads, `added_len()` for the
queue's size. `upcoming(n)` is exactly what `n` calls to `next()` return. Swaps accept
any two noncurrent entries, including across history, upcoming and added components
(`swap_places`). `clear_upcoming()` removes pending tape and added entries while
retaining history and current; `clear_added()` affects only pending additions.
`clear()` remains the complete storage reset. Existing tape and added edit operations remain available.

Structural changes and the head are committed atomically. `take_error()` reports a failed
operation; failed transactions leave the previous state intact. Only requested output
pages and a bounded database cache are resident. This first implementation stores sequence
positions explicitly on disk: building a source, shifting entries and changing shuffle
can take work proportional to the source or affected suffix. Disk storage grows with
sources and edits; no persistence of seek offsets or autoplay policy is provided here.

Tests cover navigation and edits, 3,000 random sequences of 60 operations against a vector
model, large paged sources, cross-component swaps and reopening persisted state.

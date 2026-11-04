# tape-replication

`tape.replication/2`: synchronizes a library's operation log between devices.
See [ADR 0001](../../../docs/decisions/0001-sql-tables-are-the-read-model.md)
and [ADR 0002](../../../docs/decisions/0002-crate-layout.md).

It depends on neither SQLite nor sockets: peers are reached through
`tape_network::Network`, storage through the `OpLog` trait. The adapter from
the catalog is `tape_app::CatalogLog`; a test there replicates three SQLite
catalogs over the simulated network.

## Guarantees

- **Causal delivery:** an operation is appended only after its whole causal
  past (its basis: its author's previous operations and latest `Observed`,
  see `docs/operations.md`), so every log has no gaps per author and a clock
  exactly describes a log.
- **No loss, no duplicates:** operations reach every device that keeps
  syncing with a connected set of peers, once each.
- **Log convergence:** two devices that synced, with no new edits in
  between, hold the same set of operations.
- **Idempotence:** lost responses, duplicated requests, retries and
  concurrent syncs are all safe.
- **Clocks:** an operation dated more than a day ahead of the receiver's
  clock is held back with what depends on it, treated as not received, and
  reported on both sides (`SyncReport::held`, `held_by_peer`). It is
  delivered once the receiver's clock catches up (`docs/operations.md`,
  "The timestamp").

Not guaranteed here: identical *catalogs*. That requires the SQL projection
to be independent of the order of concurrent operations, which is the
catalog's job (ADR 0001).

## Public API

- `Replicator::new(library, log, network)`, `with_wall_clock` for tests
  - `sync_with(peer)` returns a `SyncReport`: pulls, then pushes, and what
    each side held back.
  - `sync_all()` returns a stream of `SyncEvent` (`Started` / `Finished` /
    `Failed`) for every reachable peer.
  - `activity()`: a `watch` of each peer's sync, for whoever shows it:
    running with its progress (operations received / to receive, sent /
    to send, the totals known from the clocks at the start), and the
    outcome of the last one (`Interrupted` if the sync was dropped).
  - `start_server()` answers peers.
  - `handle(request)` is the server side without any network.
- `OpLog`: `clock`, `missing_from(known, limit)`, `append(ops)`. `MemoryLog`
  is the in-memory implementation; it refuses out-of-order appends and
  writes local operations through `tape_core::ops::Author`, so `Observed`
  operations appear as on a real device.
- `select_ready`: what can be appended from a received page, and what is
  held back. The rule itself is `tape_core::ops::readiness`.

## Messages

| Request | Response |
|---------|----------|
| `Hello { library }` | `Hello { clock }` |
| `Pull { library, known, limit }` | `Operations { operations, more }`, in causal order |
| `Push { library, operations, held }` | `Pushed { clock, stopped_at, held }` |
| anything malformed or for another library | `Error(RemoteError)` |

Messages use the binary encoding of `tape_core::ops::wire`: a tag byte, then
fixed-size fields, text as a `u16` length and UTF-8, operations as in the
log.

## Tests

- `src/causal.rs`, `src/messages.rs`: page selection, message round trips.
- `tests/sync.rs`: scenarios:
  - both directions;
  - relayed removal;
  - paging;
  - wrong library;
  - duplicated requests;
  - concurrent syncs;
  - `sync_all`;
  - pushes that are not causally ready;
  - devices whose clock is ten days ahead;
  - malformed requests.
- `tests/simulation.rs`: 300 seeds × 200 steps on 4 devices, with partitions,
  lost requests and responses, duplicated requests and concurrent syncs.
  Each final log is checked to have every operation after its whole basis,
  independently of the readiness rule.
  Rerun one seed with `SIM_SEED=<n> cargo test -p tape-replication --test simulation`.

## Next

- a real `Network` (TCP), discovery and pairing;
- wiring into `tape-app`: when to sync (startup, after local edits, when a
  peer appears), with time injected;
- a formal model of the exchange (Stateright or TLA+).

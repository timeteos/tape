# tape-replication

`tape.replication/14`: synchronizes a library's operation log between devices.

The specification is [ADR 0001](../../../docs/decisions/0001-operation-log-and-replication.md):
the log is the truth and the tables a projection (section 1), the operations
(section 4), the exchange (messages, guarantees) in section 5, the API the
app uses in section 6, and what it needs from the network in section 7. The
crate's place in the workspace is in
[ADR 0002](../../../docs/decisions/0002-crate-layout.md).

It depends on neither SQLite nor sockets: peers are reached through
`tape_network::Network`, storage through the `OpLog` trait. The adapter from
the catalog is `tape_app::CatalogLog`.

## Layout

- `replicator.rs`: `Replicator` (the requester's side of a sync, the
  server, activity).
- `messages.rs`: requests, responses and their encoding.
- `causal.rs`: `select_ready`, what a received page lets through and what
  is held back. The rule itself is `tape_core::ops::readiness`.
- `oplog.rs`: the `OpLog` trait and `MemoryLog`, the in-memory log of the
  tests, which refuses out-of-order appends.

The tests are listed in ADR 0001, "Implementation". Rerun one simulation
seed with `SIM_SEED=<n> cargo test -p tape-replication --test simulation`.

## Next

- a formal model of the exchange (Stateright or TLA+).

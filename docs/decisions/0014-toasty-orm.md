# 0014. Toasty for database schemas and typed queries

- Status: Accepted, implemented
- Date: 2026-11-18

## Context

Tape uses embedded Turso for the library catalog, device database and
tracklist. The catalog depends on Turso's materialized views and full-text
index, as described in [ADR 0009](0009-database-engine-and-search.md).
Declaring tables as Rust models makes the schema visible alongside the types
used to read and write it. Typed queries also remove positional row decoding
from routine storage and metadata operations.

## Decision

Use Toasty models as the source of truth for durable tables and ordinary
indexes. Keep each database's models and any native DDL in its schema module.

- [Library catalog](../../crates/data/catalog/src/schema.rs)
- [Device database](../../crates/data/storage/src/schema.rs)
- [Tracklist](../../crates/media/tracklist/src/schema.rs)

Use Toasty for routine reads and writes where the query builder is clear.
Keep native SQL for catalog projections, materialized views, full-text search,
replication reads, performance-sensitive catalog listings and aggregates, and
set-based tracklist edits. The catalog's browsing queries keep their indexes,
collations and reader pool. Replication reads use independent reader leases
so a scan cannot queue ahead of a metadata read that holds the catalog's
author lock. Device file lookups bind 32-byte blob IDs directly through
Toasty.

Tape pins Turso `0.9.0-pre.2` and Toasty `0.11.0` at adoption. The published
Toasty Turso driver for that release targets Turso 0.7. The local
[`tape-db` adapter](../../crates/data/db/src/lib.rs) uses the same pinned Turso
engine as the native queries. It also preserves 64-bit row IDs while
generating the `INTEGER PRIMARY KEY` spelling Turso requires.

### Upgrading Turso or Toasty

Evaluate each release when it becomes available. Check its changelog and the
official driver's Turso dependency against Tape's pin. Test a compatible
candidate on a branch, updating the workspace pins and lockfile and keeping
the Toasty crates on the same release. The engines used by Toasty and native
SQL must use the same Turso version. Keep the verified pins if a candidate
breaks a required feature or regresses correctness or catalog performance.

- **New Turso release.** Check the materialized views, full-text index and
  transaction behavior from ADR 0009. Verify the driver against the candidate
  Turso version, including the experimental flags used when opening a catalog.
- **New Toasty release.** Check generated DDL and SQL as well as the official
  Turso driver. When that driver supports Tape's Turso version and preserves
  the required behavior, replace the local adapter. Check 64-bit IDs above
  `i32::MAX`, file-backed and in-memory databases, and transaction boundaries
  where typed operations and native SQL use the same database. Remove adapter
  code once the official path covers it.
- **New query features.** Revisit native reads when Toasty can express their
  grouping, filtering, ordering and result types directly. Convert a query
  when the typed version is clearer and preserves its results and performance.
  A matching query plan can still hide overhead in planning, binding and
  decoding on the Rust side.

For a candidate upgrade, create fresh databases and inspect the generated
schema for keys, indexes, collations and constraints. Run
`cargo check --workspace --locked` and
`cargo test --locked -p tape-catalog -p tape-storage -p tape-tracklist -p tape-app`.
These tests exercise replay, search, transaction behavior and reopening.
Compare Turso's `EXPLAIN QUERY PLAN` for representative catalog windows,
counts and rails. Run the ignored catalog performance tests in release mode
and compare timings against the previous pins on the same fixture. Include
the device file lookup used to load audio and cover paths.

## Alternatives considered

- **SQLx.** It maps handwritten SQL results into Rust structs and can check
  static queries at compile time. Table definitions would still live in SQL,
  and the embedded Turso adapters considered at adoption targeted older
  engines.
- **Native SQL everywhere.** It gives direct control of execution. Routine
  queries still require handwritten bindings and row decoding, and table
  definitions stay separate from Rust types.

## Consequences

- The local adapter is a maintenance cost until the official driver fits.
  Moving a query to Toasty can add Rust-side work even when Turso sees the
  same SQL and uses the same index.
- A dependency upgrade that changes the database format or generated schema
  requires a version bump for the affected database and verification that
  earlier development formats are rejected. Recreate development databases
  as needed. Keep imported and exported audio safe.

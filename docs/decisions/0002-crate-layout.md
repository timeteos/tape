# 0002. Crate layout and dependency rules

- Status: Accepted
- Date: 2026-10-31

## Context

The workspace grew as a flat list of crates whose boundaries no longer match
their responsibilities:

- `tape-replication` mixes LAN discovery, pairing, a TCP transport, blob and
  database transfer, and two copies of the metadata sync logic, all wired
  directly to SQLite (`tape-catalog`). None of it can be tested without real
  sockets and real databases.
- `tape-catalog` depends on `tape-playback` (backwards), and
  `tape-replication` extracts artwork with `lofty`, which is import's job.
- `tape-storage` (a library registry) was no longer used by any crate: the
  registry lives in `tape-app`'s config store (`config.db`). It was deleted.

Some parts are independent and need to be developed and tested in isolation:
importing files, synchronizing devices, and turning UI commands into views.
Device synchronization is a distributed protocol: it must be testable with a
simulated network (partitions, lost and duplicated messages) and in-memory
storage, deterministically.

## Decision

### Layout

Crates are grouped in plain folders (folders without a `Cargo.toml`, not
crates nested inside crates). A crate's folder name is its package name
without the `tape-` prefix.

```text
apps/
  desktop/              tape (GPUI binary)
  mobile/               Expo app
crates/
  core/                 tape-core          ids, operations, clocks, wire encoding
  app/                  tape-app           commands -> views, wires the crates together
  mobile-bridge/        tape-mobile-bridge FFI for the mobile app
  data/
    catalog/            tape-catalog       per-library SQLite: operation log + read model (0001)
    catalog-model/      tape-catalog-model reference merge model, test-only (0001)
  media/
    import/             tape-import        scanning + metadata extraction
    playback/           tape-playback      audio engine
  net/
    network/            tape-network       transport traits + simulated network
    replication/        tape-replication   operation-log sync protocol
```

Target crates not created yet: `data/libraries` (the registry of the
libraries on this device, today in `tape-app`'s config store), `net/discovery` (mDNS + pairing),
`net/transfer` (blobs and database files, both client and server side),
`net/identity` (device keys and trusted peers), `data/storage`
(blob id to file, shared by all libraries of a device, see
[0003](0003-device-storage.md)), and `testkit` if simulation helpers end up
shared by several crates. They are built on `tape-network`; nothing is
ported from the previous networking code, which was deleted.

### Dependency graph (target)

```mermaid
flowchart TD
    desktop[apps/desktop]
    bridge[mobile-bridge]
    app[tape-app]
    libraries[libraries<br/>registry, device db]
    import[import]
    playback[playback]
    transfer[transfer<br/>blobs + .db, both sides]
    replication[replication<br/>op-log sync protocol]
    discovery[discovery<br/>mDNS + pairing]
    storage[storage<br/>blob id -> file, per device]
    catalog[catalog<br/>per-library SQLite]
    network[network<br/>traits, tcp/http, sim]
    identity[identity<br/>device keys, trust]

    desktop --> app
    bridge --> app
    app --> libraries
    app --> import
    app --> playback
    app --> transfer
    app --> replication
    app --> discovery
    app --> catalog
    app --> storage
    import --> storage
    playback --> storage
    transfer --> storage
    transfer --> network
    replication --> network
    discovery --> network
    discovery --> identity
    network --> identity
```

Every crate may depend on `tape-core`; it is omitted from the graph.

### Rules

1. **The catalog has no network dependency.** It is purely local.
2. **Protocol crates do not depend on storage crates.** `tape-replication`
   defines an `OpLog` trait; `tape-app` provides the adapter from
   `tape-catalog` to it. This is what allows testing the protocol with an
   in-memory log.
3. **All peer communication goes through `tape-network`.** No protocol crate
   opens sockets itself. The network trait has a real implementation and a
   simulated one used by tests.
4. **Each protocol crate owns its message types**, versioned by a protocol
   identifier (e.g. `tape.replication/1`), so an old build fails cleanly
   instead of misreading messages.
5. **Each protocol crate implements both sides** (client and server); the
   server half is fed by the network's incoming requests.
6. **Platform differences are injected, not compiled in.** Mobile-specific
   behaviour (background downloads, sandboxed file storage, local-network
   permissions) is provided by implementations of traits owned by the crates
   above, selected by the app. Crates that need one: `transfer`, `storage`,
   `network`. Why each one differs on mobile is explained in
   [0003](0003-device-storage.md).
7. **Time and randomness are injected in protocol crates**, so simulations
   can be replayed exactly from a seed.
8. **Messages carry the library id.** One device can host several libraries;
   requests for a library a peer is not trusted for are rejected.

## Alternatives considered

- **Keep the flat layout.** Works with few crates; the list is already hard
  to read and does not show which crates form a layer.
- **Crates nested inside other crates' folders** (e.g. `net/` as a facade
  crate containing sub-crates). Cargo supports it, but folders then mix
  `src/` with child crates and the facade adds a re-export layer with no
  value.

## Consequences

- Workspace members are listed per group (`crates/net/*`, ...). A glob over
  `crates/*` would also match the group folders, which have no `Cargo.toml`.
- The previous networking crates (`tape-replication` as it was, and
  `tape-protocol`) were deleted together with the app features built on
  them (joining a library, pairing, peer status, downloads), rather than
  kept until replaced: code meant to be thrown away makes it impossible to
  tell the design from what is being removed. Those features come back on
  top of `tape-network`.
- Build scripts that list crate paths (the Android Gradle build) watch the
  whole `crates/` folder instead of individual crates.

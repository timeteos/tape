# 0002. Crate layout and dependency rules

- Status: Accepted; Android and iOS bindings implemented.
  Layout not fully implemented: `data/libraries` does not exist yet, and
  the Kotlin and Swift code of `device-name` and `notifications` is still
  in the mobile bridge, not with its crate (rule 9)
- Date: 2026-10-31

## Context

The workspace grew as a flat list of crates whose boundaries no longer match
their responsibilities:

- `tape-replication` mixes LAN discovery, pairing, a TCP transport, blob and
  database transfer, and two copies of the metadata sync logic, all wired
  directly to SQLite (`tape-catalog`). None of it can be tested without real
  sockets and real databases.
- `tape-catalog` depended on the audio crate (backwards; it is now
  `tape-player`, which knows nothing of the catalog), and
  `tape-replication` extracts artwork with `lofty`, which is import's job.
- `tape-storage` (a library registry) was no longer used by any crate: the
  registry lives in `tape-app`'s config store (`config.db`). It was deleted;
  the name now belongs to the device's file storage ([0003](0003-device-storage.md)).

Some parts are independent and need to be developed and tested in isolation:
importing files, synchronizing devices, and turning UI commands into views.
Device synchronization is a distributed protocol: it must be testable with a
simulated network (partitions, lost and duplicated messages) and in-memory
storage, deterministically.

## Decision

### Layout

Crates are grouped in plain folders (folders without a `Cargo.toml`, not
crates nested inside crates). A feature crate's folder name is its package name
without the `tape-` prefix.

```text
apps/
  desktop/              tape (GPUI binary)
  mobile/               Expo app: screens, navigation, app configuration
    native/             tape-mobile        Rust entry point, app assembly and Expo bindings
crates/
  core/                 tape-core          ids, operations, clocks, wire encoding
  app/                  tape-app           commands -> views, wires the crates together
  data/
    db/                 tape-db            Toasty driver for the pinned Turso engine (0009)
    catalog/            tape-catalog       per-library SQLite: operation log + read model (0001)
    catalog-model/      tape-catalog-model reference merge model, test-only (0001)
    storage/            tape-storage       which files this device has, for all its libraries (0003)
  media/
    generative-art/     tape-generative-art       the generated picture of a new tag
    import-export/      tape-import-export        normalized copies of audio files, desktop only (0006)
    person-name/        tape-person-name      forename lookup for artist sort suggestions
    tracklist/          tape-tracklist     what plays, what played, what comes next (0007)
    player/             tape-player        the tracklist driving the platform's player (0007)
  net/
    network/            tape-network       the Network trait, the simulated and the real network (0004)
    remote/             tape-remote        request transport for player observation and control (0018)
    replication/        tape-replication   operation-log sync protocol (0001)
    transfer/           tape-transfer      downloading files from other devices (0005)
    lookup/             tape-lookup        explicit public metadata/artwork HTTP, desktop feature (0011)
    downloader/         tape-downloader    the platform's downloader, compiled per platform (0005)
  platform/
    device-name/        tape-device-name   the OS's display name for this device
    notifications/      tape-notifications local OS notifications
tools/
  uniffi-bindgen/       tape-uniffi-bindgen  generates the Kotlin and Swift bindings (0008)
```

Target crates not created yet: `data/libraries` (the registry of the
libraries on this device, today in `tape-app`'s config store), and
`testkit` if simulation helpers end up shared by several crates.

The network crates were rebuilt on `tape-network`; nothing was ported
from the previous networking code, which was deleted. Device keys, trust,
pairing and finding members again (mDNS) live in `tape-network` itself
([0004](0004-network-and-pairing.md)).

### Dependency graph (target)

```mermaid
flowchart TD
    desktop[apps/desktop]
    mobile[apps/mobile/native<br/>tape-mobile]
    app[tape-app]
    libraries[libraries<br/>registry, device db]
    import[import]
    player[player<br/>Playback, per-platform players]
    tracklist[tracklist]
    transfer[transfer<br/>downloading files]
    downloader[downloader<br/>compiled per platform]
    replication[replication<br/>op-log sync protocol]
    storage[storage<br/>blob id -> file, per device]
    catalog[catalog<br/>per-library SQLite]
    network[network<br/>traits, sim, TLS transport,<br/>device keys, pairing]
    devicename[device-name<br/>OS display name]
    notifications[notifications<br/>local OS notifications]

    desktop --> app
    desktop --> import
    desktop --> player
    desktop --> network
    desktop --> notifications
    mobile --> app
    mobile --> player
    mobile --> downloader
    mobile --> network
    mobile --> notifications
    lookup[lookup<br/>public metadata HTTP, desktop feature]
    app --> lookup
    app --> personname[person-name]
    app --> genart[generative-art]
    app --> libraries
    app --> network
    app --> devicename
    app --> notifications
    app --> player
    app --> transfer
    app --> downloader
    app --> remote[remote<br/>player RPC]
    remote --> network
    app --> replication
    app --> catalog
    app --> storage
    player --> tracklist
    transfer --> network
    transfer --> downloader
    replication --> network
```

Every crate may depend on `tape-core`; it is omitted from the graph.

### Rules

1. **The catalog has no network dependency.** It is purely local.
2. **Protocol crates do not depend on storage crates.** `tape-replication`
   defines an `OpLog` trait; `tape-app` provides the adapter from
   `tape-catalog` to it. `tape-transfer` likewise defines what it needs of
   the storage and the catalog as traits. This is what allows testing the
   protocols with in-memory fakes.
Public MusicBrainz/Cover Art Archive requests live in `tape-lookup`, an optional
desktop feature of the app ([0011](0011-metadata-and-library-care.md)); they do not
use the trusted peer network or give the catalog a network dependency.
The telemetry ping (`tape-app`'s `telemetry`, `infra/README.md`) is the
app's one other request to a server: a POST to Tape's own endpoint.

3. **All peer communication goes through `tape-network`.** No protocol crate
   opens sockets itself. The network trait has a real implementation and a
   simulated one used by tests. The one exception is the file downloads
   themselves: `tape-downloader` hands a URL to the platform's HTTP client
   (the system's on mobile, ours on desktop), because a system downloader
   can only be given a URL; the ticket that URL carries is obtained through
   `tape-network` ([0005](0005-downloads.md)).
4. **Each protocol crate owns its message types**, versioned by a protocol
   identifier (e.g. `tape.replication/0`), so an old build fails cleanly
   instead of misreading messages. For remote playback (0018), `tape-remote`
   owns the request envelope and both sides of the transport. The playback
   payloads use `tape-app` commands and view types and live in that crate
   with the selection, prompt and observation logic.
5. **Each protocol crate implements both sides** (client and server); the
   server half is fed by the network's incoming requests.
6. **Platform differences sit behind traits.** Mobile-specific behaviour
   (background downloads, sandboxed file storage, local-network
   permissions) is provided by implementations of traits owned by the
   crates above, so that tests use fakes. A service a platform does not
   have is absent rather than faked: mobile gives the app no importer
   ([0006](0006-importing-files.md)). Most are selected by the app;
   the downloader is compiled per platform inside `tape-downloader`, one
   folder holding every implementation ([0005](0005-downloads.md)). Why
   each one differs on mobile is explained in
   [0003](0003-device-storage.md).
7. **Time and randomness are injected in protocol crates**, so simulations
   can be replayed exactly from a seed.
8. **Messages carry the library id.** One device can host several libraries;
   requests for a library a peer is not trusted for are rejected.
9. **Platform code lives with its feature, not with its platform.** The
   Kotlin and Swift of a feature sit in its crate's folder, next to its
   Rust; `apps/mobile` holds the app itself (screens, navigation, app
   configuration and its Rust entry point) and no feature code:

   ```text
   crates/media/player/
     Cargo.toml, src/            Rust: Playback, the desktop player
     src/mobile.rs               opt-in UniFFI: typed records, foreign host traits and events
     android/                    Kotlin: ExoPlayer in its MediaSessionService
     ios/                        Swift: AVQueuePlayer
     package.json                the two small files that make the folder an Expo module
     expo-module.config.json
   ```

   Only a crate with platform code has `android/`, `ios/` and the two Expo
   files. Each such folder is an Expo module of its own, found by the
   app through Expo autolinking's search paths; its Kotlin and Swift are
   built by the app's Gradle and Xcode builds as usual. All the Rust still
   ends up in one native library (`libtape_mobile.so` on Android, a static
   archive packaged as an XCFramework on iOS), built by `tape-mobile`
   in `apps/mobile/native/`. This is the mobile app's Rust entry point,
   the counterpart of `apps/desktop`, and lives with the app. It holds only
   assembly: opening `TapeApp` with the phone's services, mapping JS commands
   to `AppCommand`, and views to DTOs. Its Expo bindings live there too;
   `TapeMobileBridge` remains their module name. It contains no feature code:
   players, downloads and networking stay in their feature crates, whose
   UniFFI scaffolding is linked into the app's single native library.

   Why: a feature is read, changed and reviewed as a whole. The typed mobile
   contract of the player is a Rust file and a Kotlin file in the same
   folder, not one in `crates/` and one four levels down in `apps/`.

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
- The Android Gradle build watches `crates/` and `apps/mobile/native/` for
  Rust inputs, and generates typed Kotlin bindings from the unstripped app library.
- The existing Kotlin and Swift moved out of `apps/mobile/modules`:
  `tape-discovery` (the Wi-Fi multicast lock) to `crates/net/network/`,
  the Android player to `crates/media/player/`,
  the mobile entry point and its Expo bindings to `apps/mobile/native/`
  (Rust package `tape-mobile`, JS package `tape-mobile-bridge`).
- The Android WorkManager downloader lives in `crates/net/downloader/android/`,
  with its Expo package metadata beside `Cargo.toml`. The bridge only installs
  its host; downloading stays with the feature.

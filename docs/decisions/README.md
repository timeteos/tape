# Architecture decision records

Each file records one decision: the context it was made in, the decision
itself, the alternatives that were rejected, and the consequences the code must
respect.

A record always says what holds now: when a decision is revised, its record
is rewritten (git keeps the history). A record whose code does not follow it
yet says so in its status.

| # | Title | Status |
|---|-------|--------|
| [0001](0001-operation-log-and-replication.md) | Operation log and replication | Accepted, implemented (`tape.replication/1`), including tag order; rebuild on schema change and snapshot start not implemented |
| [0002](0002-crate-layout.md) | Crate layout and dependency rules | Accepted; Android and iOS bindings implemented; layout not fully implemented (`data/libraries` does not exist yet; some platform code still in the mobile bridge) |
| [0003](0003-device-storage.md) | One storage per device, shared by all its libraries | Accepted; the `storage` table is implemented, the `libraries` table is still in the config store; the storage is one concrete type, not a trait |
| [0004](0004-network-and-pairing.md) | Network and pairing | Accepted; transport, pairing and both mobile downloaders implemented; peer address exchange and interface choice pending; real-iPhone validation and multicast entitlement question open |
| [0005](0005-downloads.md) | Downloading files from other devices | Accepted; implemented on desktop, Android and iOS (mobile UI checked on Android only); `DeleteFiles` does not hold the player's command guard |
| [0006](0006-importing-files.md) | Importing files | Accepted; desktop and received shares on mobile |
| [0007](0007-playback.md) | Playback | Accepted; desktop, Android and iOS players implemented; persistent tracklist, restart restoration, replacement confirmation and desktop paging/swaps implemented; native confirmation UI not device-validated |
| [0008](0008-native-bindings.md) | Native bindings: UniFFI between Rust and Kotlin or Swift | Accepted; implemented for Android and iOS; notification host on Android |
| [0009](0009-database-engine-and-search.md) | Database engine and search: Turso, materialized views, trigram full-text search | Accepted, implemented in `tape-catalog`; desktop search palette uses `Catalog::search` |
| [0010](0010-changing-library.md) | Changing library stops the world | Accepted, implemented (`tape-app`, `TapeApp::set_state`) |
| [0011](0011-metadata-and-library-care.md) | Desktop metadata editing, local library checks and explicit online artwork lookup | Accepted; fingerprinting and duplicate merging deferred |
| [0012](0012-paged-listings-and-rail.md) | Paged listings and their rail | Proposed; implemented; mobile draws no rail |
| [0013](0013-device-settings.md) | Device settings: one versioned value per device | Proposed; implemented on desktop; mobile edits only notifications and automatic downloads |
| [0014](0014-toasty-orm.md) | Toasty for database schemas and typed queries | Accepted, implemented |
| [0015](0015-state-versioned-commands.md) | State-versioned commands | Accepted, implemented |
| [0016](0016-navigation.md) | Navigation: page stacks in the core, for both apps | Accepted, implemented; phone checked on Android, desktop not checked visually |
| [0017](0017-track-artists.md) | The artists of a track: up to eight, stored in slots | Accepted; implemented |
| [0018](0018-remote-playback.md) | Remote playback control | Accepted and implemented |
| [0019](0019-device-rendezvous.md) | Device rendezvous for joining a library and sharing files | Proposed. Track sharing by code or QR implemented, over the LAN or a direct connection, join migration pending |

## Template

```markdown
# NNNN. Title

- Status: Proposed | Accepted | Accepted, not implemented (say which part)
- Date: YYYY-MM-DD

## Context
## Decision
## Alternatives considered
## Consequences
```

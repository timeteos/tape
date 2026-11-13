# Architecture decision records

Each file records one decision: the context it was made in, the decision
itself, the alternatives that were rejected, and the consequences the code must
respect.

A record always says what holds now: when a decision is revised, its record
is rewritten (git keeps the history). A record whose code does not follow it
yet says so in its status.

| # | Title | Status |
|---|-------|--------|
| [0001](0001-operation-log-and-replication.md) | Operation log and replication | Accepted, implemented |
| [0002](0002-crate-layout.md) | Crate layout and dependency rules | Accepted |
| [0003](0003-device-storage.md) | One storage per device, shared by all its libraries | Accepted; the `libraries` table is still in the config store |
| [0004](0004-network-and-pairing.md) | Network and pairing | Implemented; real-iPhone LAN/mDNS validation and multicast entitlement question open |
| [0005](0005-downloads.md) | Downloading files from other devices | Implemented on desktop, Android and iOS; real-iPhone background validation pending |
| [0006](0006-importing-files.md) | Importing files: normalized copies, an optional service | Accepted, implemented on desktop |
| [0007](0007-playback.md) | Playback: a tracklist, and a player per platform given a window of it | Accepted; implemented on desktop and Android |
| [0008](0008-native-bindings.md) | Native bindings: UniFFI between Rust and Kotlin or Swift | Implemented for Android and iOS; iOS player host pending |
| [0009](0009-database-engine-and-search.md) | Database engine and search: Turso, materialized views, trigram full-text search | Implemented, search palette included (desktop) |
| [0010](0010-changing-library.md) | Changing library stops the world | Accepted, implemented |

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

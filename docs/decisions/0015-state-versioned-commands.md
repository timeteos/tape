# 0015. State-versioned commands

- Status: Accepted, implemented
- Date: 2026-11-25

## Context

The UI and `tape-app` communicate asynchronously. The app publishes view models
and processes commands in queues; meanwhile, user interactions, background
projections, and audio-thread track advances can change app state while a
command is still in flight or while a UI render still holds an older snapshot.

Several commands depend on the state the UI was showing when the user acted:

- **Catalog views** (`SetRange`, `SortTracks`, `SortAlbums`, `Play`): row
  ranges and sort toggles apply to the listing on screen; `Play` starts playback
  of the current catalog view (listing or detail page) without making the UI
  reconstruct the query or track list.
- **Tracklist** (`ActivateTracklistEntry`, `ActivateQueuedEntry`,
  `SwapTracklistPlaces`, `SwapTracklistEntries`, `SwapQueuedEntries`,
  `RemoveQueuedEntry`): all reference zero-based positions in the tape or added
  queue. If the track advances or another edit lands first, those indices point
  to different entries.
- **Player** (`Seek`): a millisecond offset is meaningful only for the track
  occurrence the user was scrubbing. If the track advances to the next song
  before `Seek` runs, applying the offset seeks into the wrong track.

A frontend must never reconstruct core state (queries, sort specs, track lists,
or tracklist layouts) just to stamp commands: the core owns the state, and a
command's precondition should be enforced by the type system so a caller cannot
omit it or mix domains.

## Decision

Every stateful command domain carries an opaque, type-tagged version token,
`Version<S>`, minted in `tape-app` and echoed back by the UI on commands that
depend on that state.

### 1. The `Version<S>` token

`crates/app/src/version.rs` defines:

```rust
pub struct Version<S> {
    raw: u64,
    _state: PhantomData<fn() -> S>,
}

pub enum Catalog {}
pub enum Tracklist {}
pub enum Player {}

pub type CatalogVersion = Version<Catalog>;
pub type TracklistVersion = Version<Tracklist>;
pub type PlayerVersion = Version<Player>;
```

- **One process-wide monotonic counter.** A single `AtomicU64` starting at `1`
  mints all live tokens across all domains and across library switches
  (ADR 0010). No second "session" token is needed in view DTOs: a token from a
  closed library can never match a token minted by the next library.
- **Type-enforced in Rust and TypeScript.** `raw` is private so Rust code
  outside `tape-app` cannot construct live tokens directly (`Version::next()` is
  crate-private, while `Deserialize` remains public for IPC/FFI boundaries).
  `Default` yields `0`, which is never minted, so uninitialized default view
  models can never match a live state. `Version<S>` serializes as a decimal
  string (avoiding 53-bit precision loss in JavaScript) and is exported to
  mobile TypeScript as distinct branded types (`CatalogVersion`,
  `TracklistVersion`, `PlayerVersion`) via `ts-rs`, preventing accidental
  omission or cross-domain mix-ups at compile time.

### 2. Published views and version bump rules

Each domain publishes its current token in its view model:

| Domain | Published in | Bumps when | Does **not** bump when |
|---|---|---|---|
| `CatalogVersion` | `ListingMetadata::version`, `CatalogViewModel::Album { version, .. }`, `CatalogViewModel::Artist { version, .. }` (`CatalogViewModel::version()`) | Displayed listing, tag selection, `local_only`, sort order, or open detail page changes (including `Show`, `SetLocalOnly`, `SortTracks`, `SortAlbums`, `OpenAlbum`, `OpenArtist`, `ClosePage`, and `ShowInPanel` when it closes an open page) | `SetRange` paging, panel open/close while no page was open, background data/download/cover refreshes |
| `TracklistVersion` | `TracklistViewModel::version` | Tracklist structure changes (head advances, play source, insert, remove, swap, clear) | `ReadTracklistPage` paging, file-status or track-metadata refreshes |
| `PlayerVersion` | `PlayerViewModel::version` | Loaded track `Occurrence` changes (different track, or a different occurrence of the same track, or cleared to `None`) | Position ticks, `Seek`, `Pause`/`Resume`, or queueing tracks after the current track |

Scroll restoration is decoupled from `CatalogVersion`: `CatalogState` still
remembers the last window per view using its internal structural spec
`(shown, local_only)`. Desktop computes its local scroll key from
`CatalogViewModel`'s displayed fields, and the mobile bridge emits an explicit
canonical `LibraryViewDto::scroll_key` computed in Rust (covering the view,
all three sort keys, and `local_only`).

### 3. Versioned vs. unversioned commands

A command requires a `Version<S>` if and only if its meaning depends on the
state currently shown on screen:

- **Requires `CatalogVersion`:**
  - `CatalogCommand::SetRange { version, range }` (also requires no page open)
  - `CatalogCommand::SortTracks { version, first }` (also requires no page open)
  - `CatalogCommand::SortAlbums { version, first }` (also requires no page open)
  - `PlaybackCommand::Play { version, order }` (checked when the controller
    captures the view's query, before queueing to the playback worker)
- **Requires `TracklistVersion`:**
  - `PlaybackCommand::ActivateTracklistEntry { version, position }`
  - `PlaybackCommand::ActivateQueuedEntry { version, index }`
  - `PlaybackCommand::SwapTracklistPlaces { version, first, second }`
  - `PlaybackCommand::SwapTracklistEntries { version, first, second }`
  - `PlaybackCommand::SwapQueuedEntries { version, first, second }`
  - `PlaybackCommand::RemoveQueuedEntry { version, index }`
- **Requires `PlayerVersion`:**
  - `PlaybackCommand::Seek { version, position_ms }`

Commands that name their target explicitly or express an idempotent/relative
user intent remain unversioned:

- Explicit-ID and navigation commands: `Show(RequestType)`,
  `SetLocalOnly(bool)`, `OpenAlbum`, `OpenArtist`, `ClosePage`, `ShowInPanel`,
  `HidePanel`, `PlayCollection`, `PlayTag`, `PlayTrackNow`, `PlayNext`,
  `AddToQueue`, `ReadTracklistPage`, `ConfirmTracklistReplacement` (already
  carries its one-shot `request_id`), `TagCommand::*`, `FileCommand::*`,
  `DeviceCommand::*`, `ImportCommand::*`.
- Relative transport controls: `Resume`, `Pause`, `Stop`, `TogglePlayback`,
  `Previous`, `Skip`, `ClearTracklist`, `ClearQueue`.

`ClosePage` is intentionally unversioned: on mobile, opening an album or artist
page and immediately tapping Back before the page snapshot arrives sends
`OpenAlbum` then `ClosePage`. Requiring the not-yet-received page version would
drop fast Back taps.

`ReadTracklistPage` is likewise intentionally unversioned: it is a non-mutating
viewport read on the single tracklist (unlike `SetRange`, which selects a slice
of whichever listing happens to be active). Leaving it unversioned guarantees
that resetting to follow-head (`tape_start: None`) when closing the mobile
tracklist screen is never dropped after a quick tap-then-back, and lets
`publish_loop` remain the sole publisher of `TracklistViewModel`.

### 4. Atomic enforcement

When a versioned command arrives with a version that does not match the current
state, it is silently dropped (no error is published to status, and no side
effects such as persisting sort settings or cancelling a pending tracklist
replacement occur).

- **Catalog:** `catalog_state` owns `CatalogVersion`. `SetRange`, `SortTracks`,
  `SortAlbums`, and `PlaybackRequest::capture` check `catalog.version == version`
  directly under the catalog state's lock.
- **Tracklist & Player:** `tape-player` owns the audio-thread-mutated tracklist
  and current `Occurrence`. `PlaybackState` publishes both `version: u64` and a
  monotonic `current_occurrence: Option<u64>` revision that advances on every
  change to the current occurrence (including revisiting an earlier occurrence
  via `Previous` or `Jump`, preventing ABA races when a Tokio `watch` channel
  coalesces intermediate transitions). `tape-player::Playback` exposes two
  atomic lock-held methods:
  - `command_at_version(expected_version: u64, command: Command) -> bool`
  - `seek_occurrence(expected_occurrence: u64, position_ms: u64) -> bool`

  Native mobile lock-screen seeks emit `PlayerEvent::Seek { id, generation,
  position_ms }`, which `Playback` likewise gates on the current `generation`
  and `playing` item under the same lock.

  `AppState` maintains two small `VersionMap` tables translating between
  `tape-player`'s internal counters and process-wide `TracklistVersion` /
  `PlayerVersion` tokens. Even if two commands stamped with the same version
  arrive back-to-back before the view publisher wakes up, or the audio thread
  advances the track mid-flight, `tape-player` checks the expected raw version
  or occurrence revision under its `Core` mutex and drops the stale command
  atomically.

## Alternatives considered

- **Ad-hoc `ListingPlace { request, epoch }` + `WhileListing` wrapper + mobile
  `AppDto.session`.** Covered only catalog listings, forced callers to remember
  an optional wrapper, relied on an unclear "epoch" concept, and duplicated
  session fencing across two separate counters.
- **Public structural keys (`ListingKey { shown, local_only }`).** Solved stale
  catalog listing commands without a counter, but did not generalize to
  tracklist positions or player seeks without forcing UIs to mirror or
  reconstruct core state.
- **Global per-command sequence number.** A single sequence number shared across
  unrelated domains would cause unrelated mutations (such as a track advancing
  or a tag edit) to drop valid catalog scroll or sort commands.

## Consequences

- Every UI caller of a versioned command must read the matching `Version<S>`
  from the view model it rendered; omitting it or passing the wrong domain's
  version is a compile-time error in both Rust and TypeScript.
- Stale commands from lagging renders, double-taps, mid-drag track advances, or
  previous library sessions are dropped atomically before mutating state or
  persisting preferences.
- Mobile routes versioned library commands through `dispatchLibrary(json)` and
  versioned playback/tracklist commands through `dispatchPlayback(json)`, both
  validated against `ts-rs`-generated branded TypeScript types.
- Tests that issue consecutive mutations on the same domain (for example, two
  `SortTracks` commands in a row) must wait for the updated view model and pass
  its new version before issuing the next mutation.

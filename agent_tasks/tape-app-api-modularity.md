# Tape App API Modularity

## Context

Tape has one shared application layer, `tape-app`, currently consumed by the GPUI desktop UI. A React Native mobile UI is being added. The goal is to finalize the interaction model around `tape-app` so the mobile UI, desktop UI, and backend/application logic can evolve separately.

The intended architecture is:

```text
tape-app owns product/application state and view models.
UI shells own presentation, navigation, gestures, and rendering.
Platform components own OS integration.
```

Desktop can keep using Rust implementations for most components. Mobile needs native implementations for some components, especially playback and background downloads/storage.

## Goals

- Keep `tape-app` as the shared application boundary.
- Make the public app interaction model UI-agnostic.
- Keep view models stateless and presentation-oriented.
- Prefer stable IDs over indexes in commands and view models.
- Allow platform-specific components to be injected into `tape-app`.
- Avoid making the Rust app/domain model less readable just to satisfy FFI.
- Keep view models and controllers clean, direct, and easily auditable, because this is the code the project owner expects to read regularly.
- Define playback, storage/download, discovery, and other platform component traits clearly enough that their responsibilities can be audited without digging through platform glue.

## Auditability Requirement

The `tape-app` controller layer and view-model layer are part of the core codebase readability contract.

They should be optimized for clarity over cleverness:

- small, named functions;
- explicit state transitions;
- limited hidden side effects;
- no UI-toolkit-specific branching in shared controllers;
- no platform-specific behavior mixed into view-model construction;
- no large catch-all controller methods when a smaller command handler or projector is clearer.

Injected component traits should also be easy to audit. A reader should be able to understand what `tape-app` expects from playback, storage/download, discovery, and other platform services by reading the trait definitions and their app-side call sites.

Avoid vague service boundaries such as:

```rust
trait PlatformService {
    async fn execute(&self, command: PlatformCommand) -> Result<PlatformResult, AppError>;
}
```

Prefer focused boundaries:

```rust
trait PlaybackService { ... }
trait BlobStoreService { ... }
trait PeerDiscoveryService { ... }
```

Platform glue, FFI DTO conversion, and generated binding code may be boring or mechanical. The app controllers, view models, and service traits should remain clean enough to review manually.

## View Model Rules

View models should be snapshots of presentation data. They should not own UI state, platform resources, or long-lived behavior.

View models should not contain:

- GPUI-specific state;
- React Native-specific state;
- modal ownership;
- navigation stack state;
- scroll physics;
- pixel offsets;
- platform handles;
- pending async tasks;
- file picker state;
- native playback/session objects.

View models may contain:

- stable entity IDs;
- display labels;
- row data;
- selected/current IDs;
- operation state;
- availability/progress state;
- counts and ranges;
- capabilities exposed by the current platform/session.

The UI decides how to present a view model: screen, modal, sheet, banner, sidebar, route, toast, etc.

## Prefer IDs Over Indexes

Public commands and view models should prefer IDs over indexes.

Good:

```rust
SelectTrack { track_id: TrackId }
PlayTrack { track_id: TrackId }
OpenAlbum { album_id: AlbumId }
DownloadAlbum { album_id: AlbumId }
OpenArtist { artist_id: ArtistId }
AddTagToTrack { track_id: TrackId, tag_id: TagId }
```

Avoid public APIs like:

```rust
SelectTrackIndex { index: usize }
OpenAlbumIndex { index: usize }
OpenArtistIndex { index: usize }
```

Indexes are acceptable inside a single published window when they are purely local rendering details. They should not be used as durable app state or action targets, because sorting, filtering, search, and async updates can invalidate them.

Existing index-based state such as selected album/artist indexes should eventually move toward ID-based state.

## Stateless View Models

The app should not rely on view models as owners of state. A view model is a derived output of `tape-app` state.

The model should be:

```text
command/event input -> tape-app state changes -> subscriptions publish new view models
```

Not:

```text
UI mutates view model -> app infers state from the mutated view model
```

For example, `TrackData` can expose a window of rows, but the durable selected track should live in app state as `Option<TrackId>`, not as a row index or mutable row flag owned by the UI.

Selection/current flags can still be included in row view models for convenience, but they should be derived from IDs at publish time and only for the published row window.

## Command Semantics

Commands should represent user intent, not UI gestures.

Good:

```rust
SetSearchQuery { query: String }
SetLibraryGroupBy { group_by: LibraryGroupBy }
SetLibraryTrackVisibleRange { start: usize, end: usize }
PlayTrack { track_id: TrackId }
PausePlayback
SeekPlayback { position_ms: u64 }
StartPeerDiscovery
PairWithPeer { peer_id: PeerId }
DownloadTrack { track_id: TrackId }
DownloadTag { tag_id: TagId }
```

Avoid:

```rust
ClickedTrackRow
PressedDesktopShortcut
OpenedGpuiModal
ScrolledPixels
TappedReactNativeCell
```

Commands may return immediate dispatch/validation errors, but UIs should not depend on commands returning the final state. Final state should arrive through subscriptions/view model updates.

This lets GPUI keep its current direct/sync-ish integration while mobile can adapt the same app model to Kotlin/Swift/RN events.

## Surface State

Global status is useful, but surface-specific long-running state should be exposed near the relevant surface.

Examples:

```rust
ReplicationViewModel {
    peers,
    discovery_state,
    pairing_state,
}

LibraryViewModel {
    header,
    selected_track_id,
    data,
}

OperationsViewModel {
    operations,
}
```

Avoid forcing a mobile screen to infer local state only from a global `last_error`.

## Injectable Components

`tape-app` should accept platform components at construction time. These components are the boundary between shared app logic and OS-specific behavior.

The first required injectable components are:

- playback;
- platform blob transfer/storage execution.

Likely future injectable components:

- peer discovery;
- file picking/import access;
- background scheduling;
- media session / lockscreen controls;
- notifications;
- platform capability reporting.

## Playback Component

Playback should be an app-facing abstraction.

Desktop can wire the existing Rust `tape-playback` session.

Mobile can wire a native playback implementation so it can use:

- native audio focus;
- lockscreen controls;
- route picker;
- AirPlay or equivalent platform routing;
- background audio behavior.

Sketch:

```rust
trait PlaybackService {
    async fn play(&self, request: PlaybackRequest) -> Result<(), AppError>;
    async fn pause(&self) -> Result<(), AppError>;
    async fn seek(&self, position_ms: u64) -> Result<(), AppError>;
    async fn stop(&self) -> Result<(), AppError>;
    async fn snapshot(&self) -> Result<PlaybackSnapshot, AppError>;
    fn subscribe(&self) -> PlaybackEventStream;
}
```

The trait shape is illustrative. The important part is that `tape-app` should issue playback intent and consume playback state without caring whether the implementation is Rust or native.

## Storage And Download Component

Background downloads are a requirement. Mobile platforms heavily constrain background execution, so downloads/storage cannot be assumed to be a simple foreground Rust task on every platform.

The database/catalog boundary must remain explicit:

- `tape-catalog` owns catalog database access and blob-cache metadata;
- `tape-replication` may keep using `tape-catalog` for shared replication/catalog protocol work;
- both crates are shared Rust code and can be used on desktop and mobile;
- platform injection should not hide catalog database access behind a broad storage service.

The part that needs compartmentalization is blob handling that depends on platform execution and OS storage constraints.

`tape-app` should accept a focused platform blob component that owns platform-specific transfer execution and local blob persistence mechanics, while `tape-app` continues to use `tape-catalog` for app-facing catalog state and blob-cache status records.

Desktop can wire a Rust implementation.

Mobile can wire a native implementation backed by Android/iOS background download APIs where needed.

The shared app layer should still own product intent:

- user requested track download;
- user requested album download;
- user requested tag download;
- track is available locally/remotely/missing/downloading;
- download progress should be reflected in view models.
- blob-cache metadata is read/written through `tape-catalog`.

The platform blob component should own OS execution details:

- background transfer scheduling;
- storage location;
- resume behavior;
- platform permissions;
- lifecycle integration;
- final local file/blob handoff.

The platform component should not be a generic database-backed blob store. It should not become the place where product/catalog queries live. `tape-app` can query `tape-catalog`, decide what blobs/tracks need work, update blob-cache status through `tape-catalog`, and ask the platform component to execute the blob transfer/storage work.

Sketch:

```rust
trait BlobTransferService {
    async fn request_blob_download(&self, request: BlobDownloadRequest) -> Result<OperationId, AppError>;
    async fn cancel_download(&self, operation_id: OperationId) -> Result<(), AppError>;
    fn subscribe(&self) -> BlobTransferEventStream;
}

struct BlobDownloadRequest {
    blob_id: BlobId,
    source: BlobDownloadSource,
    expected_size_bytes: Option<u64>,
    file_extension: Option<String>,
}

enum BlobTransferEvent {
    Progress {
        operation_id: OperationId,
        blob_id: BlobId,
        downloaded_bytes: u64,
        total_bytes: Option<u64>,
    },
    Completed {
        operation_id: OperationId,
        blob_id: BlobId,
        local_path: PathBuf,
    },
    Failed {
        operation_id: OperationId,
        blob_id: BlobId,
        message: String,
    },
}
```

Again, the trait shape is illustrative. The key architectural point is that platform blob execution is replaceable while catalog/database access remains in `tape-catalog` and app-level download intent remains shared in `tape-app`.

## Discovery And Networking

Native discovery is useful on mobile because Android/iOS expose platform-specific DNS-SD/mDNS APIs, permissions, and lifecycle constraints.

However, after a peer is discovered, replication protocol logic should remain in Rust unless a platform constraint forces otherwise.

Preferred split:

```text
native mobile:
  mDNS/DNS-SD discovery, permissions, lifecycle hooks

Rust:
  pairing protocol, replication protocol, catalog sync, blob protocol
```

Native discovery should feed peer events into `tape-app`, for example:

```rust
PeerDiscovered { node_id, device_name, address, port }
PeerLost { node_id }
```

Then `tape-app` updates the replication/pairing view models.

## FFI Boundary

Do not make the internal Rust app/domain model awkward just to satisfy mobile FFI.

Keep internal Rust readable and idiomatic:

- `Range<usize>`;
- `PathBuf`;
- strong ID newtypes;
- domain enums;
- app-specific structs.

If the mobile bridge needs simpler shapes, add a mechanical DTO/conversion layer at the edge:

```rust
struct TrackDataDto {
    total_count: u32,
    visible_start: u32,
    visible_end: u32,
    rows: Vec<TrackRowDto>,
}
```

Agents can maintain this bridge layer. It should not dictate the core app model.

## Acceptance Criteria

- Public app commands use domain intent and stable IDs, not UI gestures or durable indexes.
- View models remain derived snapshots and do not own UI/platform state.
- Selection/current playback state is represented by IDs in app state.
- `tape-app` can be constructed with a playback implementation supplied by the shell.
- `tape-app` can be constructed with a platform blob transfer/storage execution implementation supplied by the shell.
- Catalog database access and blob-cache metadata remain in `tape-catalog`, not behind a generic platform storage service.
- Shared replication/catalog protocol database access remains in `tape-replication` and `tape-catalog`.
- Desktop can keep using Rust playback and Rust storage/download implementations.
- Mobile can use native playback and native background download/storage implementations.
- Native discovery can feed discovered/lost peers into `tape-app`.
- Shared replication/pairing/catalog logic remains in Rust unless a concrete platform constraint requires moving it.
- FFI-specific DTOs, if needed, live at the bridge edge and do not leak into core app/domain readability.

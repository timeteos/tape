# tape-app / tape-replication Specs

## Goal

`tape-app` should orchestrate replication without owning the network protocol.

The UI talks only to `tape-app`. `tape-app` exposes commands and view models, owns local task lifecycle, and translates user intent into calls to `tape-replication`.

`tape-replication` owns peer discovery, pairing exchange, network transport, sync, peer liveness checks, and remote blob download.

## Non-Goals

- `tape-ui` must not call `tape-replication` directly.
- `tape-app` must not implement LAN discovery, wire protocol messages, or TCP request handling.
- Library metadata sync must not imply automatic audio file download.
- Pairing keys are short-lived local-network authorization, not account authentication.

## Responsibilities

### tape-app

- Start and stop replication-related tasks.
- Expose user-facing commands.
- Publish connection, pairing, sync, and download view models.
- Store selected peer state through the catalog/store layer when needed.
- Refresh library projections after metadata sync.
- Decide when UI surfaces should be invalidated.
- Convert technical replication errors into app-level status messages.

### tape-replication

- Advertise a running Tape app on the local network.
- Discover nearby Tape apps.
- Generate and validate short-lived pairing sessions.
- Open replication transports to peers.
- Run metadata sync through operation push/pull.
- Check peer reachability.
- Download remote track blobs on request.
- Persist replication state through `tape-store` where appropriate.

### tape-protocol

- Define wire messages exchanged after peers are communicating.
- Define pairing/sync message payloads if they cross the network protocol.
- Remain independent from app UI state and local task orchestration.

## App Commands

These are commands exposed by `AppShell` and internally represented as `AppCommand`.

### Connect To Library

User intent: this device is new or empty and wants to join an existing library.

```rust
pub fn start_library_discovery(&self) -> Result<(), AppError>;
pub fn stop_library_discovery(&self) -> Result<(), AppError>;
pub fn submit_pairing_code(&self, code: String) -> Result<(), AppError>;
```

Expected behavior:

- `start_library_discovery` starts browsing the LAN for advertised Tape peers.
- While browsing, `tape-app` publishes `ConnectLibraryViewModel::Scanning`.
- When a peer is found, `tape-app` publishes `PeerFound`.
- The UI asks the user for a 6-character uppercase alphanumeric code.
- `submit_pairing_code` sends the code to the selected discovered peer.
- If valid, `tape-app` stores/activates the peer and starts metadata sync.
- If invalid, `tape-app` publishes a pairing failure and allows retry.

### Allow New Device To Connect

User intent: this device already has a library and allows another device to join.

```rust
pub fn start_pairing_server(&self) -> Result<(), AppError>;
pub fn cancel_pairing_server(&self) -> Result<(), AppError>;
```

Expected behavior:

- `start_pairing_server` asks `tape-replication` to advertise this library and create a short-lived pairing session.
- `tape-replication` returns a 6-character uppercase alphanumeric code.
- `tape-app` publishes that code in a pairing view model.
- `tape-app` waits for a remote device to present the code.
- If accepted, the new peer is stored and initial metadata sync can begin.
- The code expires after a short TTL and must be regenerated.

### Sync Library Metadata

User intent: update the local DB with remote metadata changes and send local metadata changes.

```rust
pub fn sync_library(&self, peer_id: PeerId) -> Result<(), AppError>;
pub fn sync_all_libraries(&self) -> Result<(), AppError>;
```

Expected behavior:

- Sync uses operation push/pull through `tape-replication`.
- Sync updates metadata/catalog state only.
- Sync does not automatically download audio blobs.
- After successful sync, `tape-app` refreshes library rows, albums, artists, tracklist lookup, and status.
- Sync result includes pushed operation count, pulled operation count, accepted operation count, and remote clock.

### Download Remote Tracks

User intent: make selected remote tracks playable offline on this device.

```rust
pub fn download_track(&self, track_id: TrackId, peer_id: PeerId) -> Result<(), AppError>;
pub fn download_tracks(&self, track_ids: Vec<TrackId>, peer_id: PeerId) -> Result<(), AppError>;
pub fn download_tracks_with_tag(&self, tag_id: TagId, peer_id: PeerId) -> Result<(), AppError>;
```

Expected behavior:

- Downloads fetch audio blobs, not metadata operations.
- Downloads are explicit user/app commands.
- Download status is published separately from metadata sync status.
- Track availability in library rows updates as blobs become available locally.
- Missing remote blobs are reported per track.

### Check Peer Status

User intent: know whether a known or discovered peer is available.

```rust
pub fn refresh_peer_status(&self, peer_id: PeerId) -> Result<(), AppError>;
pub fn refresh_all_peer_statuses(&self) -> Result<(), AppError>;
```

Expected behavior:

- `tape-app` asks `tape-replication` to probe peers.
- Status distinguishes at least `Available`, `Offline`, `Pairing`, `Syncing`, and `Error`.
- Status checks should be lightweight and should not imply full sync.
- `tape-app` may periodically refresh known peer status in the background.

## View Models

Replication should be a separate app surface, not encoded into `LibraryViewModel`.

```rust
pub struct ReplicationViewModel {
    pub connect: ConnectLibraryViewModel,
    pub allow_connect: AllowConnectViewModel,
    pub peers: Vec<PeerViewModel>,
    pub active_tasks: Vec<ReplicationTaskViewModel>,
    pub last_error: Option<String>,
}
```

### Connect Library View

```rust
pub enum ConnectLibraryPhase {
    Idle,
    Scanning,
    PeerFound,
    Pairing,
    Syncing,
    Connected,
    Failed,
}

pub struct ConnectLibraryViewModel {
    pub phase: ConnectLibraryPhase,
    pub peer: Option<DiscoveredPeerViewModel>,
    pub code_len: usize,
    pub message: Option<String>,
}
```

Notes:

- The pairing code itself is typed locally in the UI and submitted through a command.
- The app can expose `code_len = 6` so the UI does not hardcode validation rules.
- `PeerFound` means the UI should show the key input.

### Allow Connect View

```rust
pub enum AllowConnectPhase {
    Idle,
    Advertising,
    AwaitingCode,
    Connecting,
    Connected,
    Expired,
    Failed,
}

pub struct AllowConnectViewModel {
    pub phase: AllowConnectPhase,
    pub code: Option<String>,
    pub expires_at_unix_ms: Option<i64>,
    pub connected_peer: Option<PeerViewModel>,
    pub message: Option<String>,
}
```

### Peer View

```rust
pub enum PeerStatus {
    Available,
    Offline,
    Pairing,
    Syncing,
    Error,
}

pub struct PeerViewModel {
    pub peer_id: PeerId,
    pub node_id: String,
    pub device_name: String,
    pub status: PeerStatus,
    pub last_seen_unix_ms: Option<i64>,
    pub last_sync_started_at_unix_ms: Option<i64>,
    pub last_sync_finished_at_unix_ms: Option<i64>,
    pub last_error: Option<String>,
}
```

### Replication Task View

```rust
pub enum ReplicationTaskKind {
    Discover,
    Pair,
    SyncMetadata,
    DownloadTracks,
    ProbeStatus,
}

pub enum ReplicationTaskState {
    Running,
    Completed,
    Failed,
}

pub struct ReplicationTaskViewModel {
    pub id: String,
    pub kind: ReplicationTaskKind,
    pub state: ReplicationTaskState,
    pub peer_id: Option<PeerId>,
    pub progress: Option<ReplicationProgress>,
    pub message: Option<String>,
}
```

## tape-replication Public API Shape

The exact implementation can differ, but `tape-app` needs an API with this shape.

```rust
pub struct DiscoveredPeer {
    pub node_id: NodeId,
    pub device_name: String,
    pub address: std::net::SocketAddr,
}

pub enum DiscoveryEvent {
    PeerFound(DiscoveredPeer),
    PeerLost(NodeId),
}

pub struct PairingCode(pub String);

pub struct PairingSession {
    pub code: PairingCode,
    pub expires_at_unix_ms: i64,
}

pub struct ReplicationManager<Store> {
    // owns discovery, advertising, transport setup and sync helpers
}
```

Required operations:

```rust
impl<Store> ReplicationManager<Store> {
    pub async fn discover_peers(&self) -> Result<impl Stream<Item = DiscoveryEvent>, ReplicationError>;
    pub async fn start_pairing_server(&self) -> Result<PairingSession, ReplicationError>;
    pub async fn submit_pairing_code(
        &self,
        peer: DiscoveredPeer,
        code: PairingCode,
    ) -> Result<PairedPeer, ReplicationError>;
    pub async fn probe_peer(&self, peer: &PairedPeer) -> Result<PeerReachability, ReplicationError>;
    pub async fn sync_metadata(&self, peer: &PairedPeer) -> Result<SyncSummary, ReplicationError>;
    pub async fn download_tracks(
        &self,
        peer: &PairedPeer,
        tracks: Vec<TrackId>,
    ) -> Result<BlobDownloadSummary, ReplicationError>;
}
```

## Task Lifecycle In tape-app

`tape-app` should run replication work on its existing runtime and publish view updates through a dedicated watch channel.

Proposed `AppShell` additions:

```rust
pub fn replication_view(&self) -> ReplicationViewModel;
pub fn subscribe_replication(&self) -> watch::Receiver<ReplicationViewModel>;
```

Proposed controller additions:

- Add `replication_view: watch::Sender<ReplicationViewModel>`.
- Add `last_replication_view`.
- Add `DirtyViews::replication`.
- Add `ProjectionState.replication`.
- Add a small task registry for long-running discovery, pairing, sync, and downloads.

The controller must not block on long-running network work inside the command loop. Commands should spawn tasks and receive task events back through an internal channel.

## Event Flow

### Connect To Existing Library

1. UI calls `AppShell::start_library_discovery`.
2. `tape-app` spawns a discovery task.
3. `tape-app` publishes `ConnectLibraryPhase::Scanning`.
4. `tape-replication` emits `DiscoveryEvent::PeerFound`.
5. `tape-app` publishes `ConnectLibraryPhase::PeerFound`.
6. UI enables the pairing-code input.
7. UI calls `AppShell::submit_pairing_code(code)`.
8. `tape-app` sends code to `tape-replication`.
9. If accepted, `tape-app` stores peer state and publishes `Syncing`.
10. `tape-app` starts metadata sync.
11. On sync success, `tape-app` refreshes library surfaces and publishes `Connected`.

### Allow New Device

1. UI calls `AppShell::start_pairing_server`.
2. `tape-app` asks `tape-replication` to advertise and create a pairing session.
3. `tape-app` publishes the pairing code and expiration.
4. Remote device submits the code.
5. `tape-replication` validates it.
6. `tape-app` receives paired-peer event.
7. `tape-app` stores peer state and optionally starts initial metadata sync.

### Metadata Sync

1. UI or background task calls sync command.
2. `tape-app` marks peer as `Syncing`.
3. `tape-replication` runs push/pull operation sync.
4. `tape-app` persists/observes resulting replication state.
5. `tape-app` refreshes affected surfaces.
6. Peer status returns to `Available` or `Error`.

### Track Download

1. UI requests track download.
2. `tape-app` starts a download task.
3. `tape-replication` fetches blobs.
4. `tape-store` records local blob availability.
5. `tape-app` refreshes track availability rows.
6. Download task completes or reports per-track errors.

## Open Questions

- Peer identity type: reuse `NodeId` directly in app view models, or introduce an app-level `PeerId`.
- Done: discovery mechanism is mDNS/DNS-SD for `_tape._tcp.local.`.
- Done for first slice: pairing transport uses a separate short-lived TCP endpoint advertised through mDNS.
- Pairing code TTL and retry limits.
- Whether the app should always advertise itself or only advertise during explicit “allow connect”.
- Whether initial metadata sync should start automatically after pairing.
- Whether blob downloads should be queued globally with pause/resume/cancel.

## First Implementation Slice

1. Add `ReplicationViewModel` and split subscription in `tape-app`.
2. Add `AppCommand::StartLibraryDiscovery`, `StopLibraryDiscovery`, and `SubmitPairingCode`.
3. Move the current UI-local connect modal state into `ReplicationViewModel`.
4. Done: add the `tape-replication` discovery/pairing API boundary.
5. Done: add tests for view model transitions and command publishing.
6. Done: implement mDNS discovery and TCP pairing behind the same API.

## Implemented Slice Notes

- `tape-replication` now browses and advertises `_tape._tcp.local.` through mDNS/DNS-SD.
- `start_pairing_server` generates a short-lived 6-character code, opens a local TCP pairing endpoint, and advertises it.
- `submit_pairing_code` sends the typed code to the discovered peer and receives the peer identity when accepted.
- `tape-app` keeps discovery alive in a controller task and publishes `PeerFound` / `PeerLost` through `ReplicationViewModel`.
- Peer persistence and automatic metadata sync after successful pairing are still follow-up work.

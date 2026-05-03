# Connection, Sync, And Download Queue Migration

## Goal

Create a distinct connection layer and make metadata sync, initial database setup, and blob downloads use it.

The target user is a mobile phone with an unreliable connection to the main node. The app must be able to:

- fetch the initial database during setup as a tracked, cancellable, blocking operation;
- download large batches of files with live progress;
- resume queued downloads when the main node becomes reachable again;
- keep a connection indicator visible in the UI at all times;
- update the UI immediately when a request succeeds or fails because of peer reachability;
- keep connection status driven by the connection layer, not by ad hoc UI/controller probes.

This migration is larger than `mobile-connection-download-progress.md`. That file is the UI/progress task. This file is the backend architecture needed to make that task robust.

## Current Architecture

Important existing files:

- `crates/tape-replication/src/lib.rs`
  - Defines `ReplicationTransport`.
  - Defines `Replicator<T>`.
  - Defines `TcpJsonTransport`.
  - Implements the TCP JSON protocol and server request handling.
- `crates/tape-replication/src/manager.rs`
  - `ReplicationManager` currently mixes discovery, pairing, server advertising, peer probes, metadata sync, DB fetch, and blob/artwork downloads.
- `crates/tape-app/src/app_shell.rs`
  - `AppShell::open` creates `ReplicationManager` internally.
  - `AppShellServices` currently injects `playback` and `storage`, but not connection.
- `crates/tape-app/src/components.rs`
  - `AppStorage` is the injection model to follow.
  - `BlobTransferService` currently delegates directly to `ReplicationManager::download_tracks`.
- `crates/tape-app/src/controller/commands.rs`
  - `start_download_from_main_node` probes the peer, marks blobs as `Downloading`, creates one running task, then only updates progress on completion.
  - `SyncLibrary` and `SyncAllLibraries` are not wired to the real sync engine yet.
- `crates/tape-app/src/controller/replication.rs`
  - Directly mutates `ReplicationViewModel` for discovery, pairing, DB fetch, download completion, and peer status.
- `crates/tape-catalog/src/catalog.rs`
  - Local writes append operations and apply projections, but there is no operation event stream for automatic sync.
- `agent_tasks/mobile-connection-download-progress.md`
  - Describes the mobile UI and DTO expectations for connection status and download progress.

Important current behavior:

- Catalog writes already store domain operations in `operations`, not raw SQL.
- `apply_local` inserts the operation and applies projection SQL in one transaction.
- Listening metrics are operations too: `RecordListen` and `RecordListeningTime`.
- Metadata sync exists in `tape-replication`, but the app does not trigger it after local writes.
- Connection status is derived from controller actions and explicit probes, not from a persistent connection service.
- Download progress is item-total only at start and finish.
- Initial database download during pairing is not represented as a durable job.

## Target Layering

Use these boundaries:

1. `tape-replication`
   - Low-level protocol types and concrete transports.
   - TCP JSON can stay here for now.
   - Server handling can stay here.
   - Discovery and pairing can stay here until a later split.

2. `tape-app::connection`
   - App-facing connection service trait and concrete Rust implementation.
   - Owns peer reachability status, ping loop, retry policy, and connection events.
   - Wraps `TcpJsonTransport` or `ReplicationManager` internally.
   - Exposes protocol operations to sync/download code.

3. `tape-app::sync`
   - Metadata sync engine.
   - Subscribes to catalog operation events.
   - Coalesces local writes into sync jobs.
   - Uses `ConnectionService` for all network operations.

4. `tape-app::transfers`
   - Durable transfer/download queue.
   - Owns initial database fetch jobs and blob download jobs.
   - Uses `ConnectionService` for all network operations.
   - Emits progress events.

5. `tape-app::controller`
   - Projects connection/job/sync events into existing view models.
   - Should not open sockets directly.
   - Should not be the source of truth for long-running jobs.

## New Connection Service

Add a new module:

- `crates/tape-app/src/connection.rs`

Export it from:

- `crates/tape-app/src/lib.rs`

The trait should be object-safe and injectable like `AppStorage`.

Suggested public types:

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PeerConnectionState {
    Unknown,
    Connecting,
    Available,
    Offline,
    Degraded,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PeerConnectionSnapshot {
    pub peer_id: PeerId,
    pub node_id: NodeId,
    pub device_name: String,
    pub state: PeerConnectionState,
    pub last_checked_at_unix_ms: Option<i64>,
    pub last_success_at_unix_ms: Option<i64>,
    pub last_error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConnectionEvent {
    PeerStatus(PeerConnectionSnapshot),
    RequestStarted {
        peer_id: PeerId,
        purpose: ConnectionPurpose,
    },
    RequestSucceeded {
        peer_id: PeerId,
        purpose: ConnectionPurpose,
    },
    RequestFailed {
        peer_id: PeerId,
        purpose: ConnectionPurpose,
        message: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConnectionPurpose {
    Probe,
    MetadataSync,
    InitialDatabaseFetch,
    BlobDownload,
    ArtworkDownload,
    Pairing,
}
```

Suggested trait:

```rust
pub trait ConnectionService: Send + Sync {
    fn subscribe(&self) -> broadcast::Receiver<ConnectionEvent>;

    fn status<'a>(
        &'a self,
        peer_id: PeerId,
    ) -> AppFuture<'a, Option<PeerConnectionSnapshot>>;

    fn register_peer<'a>(
        &'a self,
        peer: PairedPeer,
    ) -> AppFuture<'a, Result<(), AppError>>;

    fn unregister_peer<'a>(
        &'a self,
        peer_id: PeerId,
    ) -> AppFuture<'a, Result<(), AppError>>;

    fn probe<'a>(
        &'a self,
        peer: PairedPeer,
    ) -> AppFuture<'a, Result<PeerConnectionSnapshot, AppError>>;

    fn hello<'a>(
        &'a self,
        peer: PairedPeer,
        request: HelloRequest,
        purpose: ConnectionPurpose,
    ) -> AppFuture<'a, Result<PeerHello, AppError>>;

    fn push_operations<'a>(
        &'a self,
        peer: PairedPeer,
        request: PushOperations,
    ) -> AppFuture<'a, Result<PushOperationsAck, AppError>>;

    fn pull_operations<'a>(
        &'a self,
        peer: PairedPeer,
        request: PullOperations,
    ) -> AppFuture<'a, Result<PullOperationsResponse, AppError>>;

    fn fetch_database<'a>(
        &'a self,
        peer: PairedPeer,
        destination: PathBuf,
        progress: ProgressSink,
    ) -> AppFuture<'a, Result<u64, AppError>>;

    fn fetch_blob<'a>(
        &'a self,
        peer: PairedPeer,
        blob_id: BlobId,
        blob_root: PathBuf,
        progress: ProgressSink,
    ) -> AppFuture<'a, Result<BlobPayload, AppError>>;

    fn fetch_track_artwork<'a>(
        &'a self,
        peer: PairedPeer,
        track_id: TrackId,
        blob_root: PathBuf,
        progress: ProgressSink,
    ) -> AppFuture<'a, Result<BlobPayload, AppError>>;
}
```

`ProgressSink` can start simple:

```rust
pub type ProgressSink = Arc<dyn Fn(ConnectionProgress) + Send + Sync>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectionProgress {
    pub received_bytes: Option<u64>,
    pub total_bytes: Option<u64>,
}
```

Notes:

- Do not try to use `dyn ReplicationTransport` directly unless it is made object-safe. The existing `ReplicationTransport` uses `async fn` and works well as a generic, not as a trait object.
- It is acceptable for `ConnectionService` to expose protocol-level methods directly.
- The first concrete implementation can be `RustConnectionService`.
- `RustConnectionService` can use `TcpJsonTransport` internally.
- Every method must update peer status immediately on success or failure and emit `ConnectionEvent`.
- A background heartbeat should emit status every 5 seconds.
- A background probe should ping known peers every 8 seconds.
- On request success, mark peer `Available`.
- On connect/read/write timeout or connection refusal, mark peer `Offline`.
- Keep timeouts short for probes, around 2 seconds. Use longer timeouts for transfers.

## App Construction Wiring

Change `AppShellServices` in `crates/tape-app/src/app_shell.rs` to inject connection:

```rust
pub struct AppShellServices {
    pub playback: Arc<dyn PlaybackService>,
    pub storage: Arc<dyn AppStorage>,
    pub connection: Arc<dyn ConnectionService>,
    pub transfer_queue: Arc<dyn TransferQueue>,
    pub sync_engine: Arc<dyn SyncEngine>,
}
```

This exact shape may need adjustment because `transfer_queue` and `sync_engine` need `catalog`, `storage`, and `connection`. If construction order becomes awkward, use this intermediate target:

```rust
pub struct AppShellServices {
    pub playback: Arc<dyn PlaybackService>,
    pub storage: Arc<dyn AppStorage>,
    pub connection: Arc<dyn ConnectionService>,
}
```

Then construct the default Rust sync engine and transfer queue inside `AppShell::open` from those services.

Update both app constructors:

- `apps/tape/src/main.rs`
- `crates/tape-mobile-bridge/src/lib.rs`

Do not let `AppShell::open` create `ReplicationManager` as the only connection authority anymore. If `ReplicationManager` is still needed for server/discovery/pairing, wrap it inside the concrete `RustConnectionService` or keep it as an internal dependency of connection/discovery services.

## Catalog Operation Event Stream

Add an event stream to `Catalog` so every local operation can wake sync, including playback metrics.

Files:

- `crates/tape-catalog/src/catalog.rs`
- `crates/tape-catalog/src/lib.rs`

Suggested type:

```rust
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CatalogOperationEvent {
    pub operation: Operation,
}
```

Add to `CatalogInner`:

```rust
operation_events: broadcast::Sender<CatalogOperationEvent>,
```

Add method:

```rust
pub fn subscribe_operations(&self) -> broadcast::Receiver<CatalogOperationEvent>;
```

In `apply_local`, after the DB transaction commits successfully, send the event:

```rust
let _ = self.inner.operation_events.send(CatalogOperationEvent {
    operation: operation.clone(),
});
```

Do not emit for remote operations at first, unless a later sync policy needs follow-up sync after pulling.

This is required because listening metrics are written by playback through the catalog, not only through app controller commands.

## Sync Engine

Add:

- `crates/tape-app/src/sync.rs`

Suggested public trait:

```rust
pub trait SyncEngine: Send + Sync {
    fn subscribe(&self) -> broadcast::Receiver<SyncEvent>;

    fn request_sync<'a>(
        &'a self,
        peer: PairedPeer,
        reason: SyncReason,
    ) -> AppFuture<'a, Result<JobId, AppError>>;

    fn cancel<'a>(
        &'a self,
        job_id: JobId,
    ) -> AppFuture<'a, Result<(), AppError>>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SyncReason {
    LocalOperation,
    Manual,
    ConnectionRestored,
    Startup,
}
```

The sync engine should:

- subscribe to `Catalog::subscribe_operations`;
- debounce/coalesce local operations, for example 500 ms to 2 s;
- enqueue or run one metadata sync job per peer;
- use `ConnectionService::hello`, `push_operations`, and `pull_operations`;
- never construct `TcpJsonTransport` directly;
- mark sync jobs `waiting_for_connection` when the peer is offline;
- resume sync when `ConnectionEvent::PeerStatus` changes to `Available`;
- write peer replication state as today.

Initial implementation can reuse the algorithm from `Replicator::sync_once`:

1. read local clock;
2. `hello`;
3. push operations missing from peer clock;
4. read local clock again;
5. pull peer operations missing from local clock;
6. apply pulled operations;
7. write peer replication state.

The app command handling should change:

- `SyncLibrary(peer_id)` should call the sync engine for that peer.
- `SyncAllLibraries` should enqueue one sync job per paired peer.
- Local catalog writes should rely on the catalog event stream, not manual command-specific calls.

## Durable Job Queue

Long-running work must not be represented only by `ReplicationTaskViewModel`.

Add local, non-replicated tables to the catalog DB. These are local app/runtime state, not domain operations.

File:

- `crates/tape-catalog/src/migration.rs`

Suggested tables:

```sql
CREATE TABLE IF NOT EXISTS jobs (
    id TEXT PRIMARY KEY,
    kind TEXT NOT NULL,
    peer_node_id TEXT,
    state TEXT NOT NULL,
    priority INTEGER NOT NULL DEFAULT 0,
    attempts INTEGER NOT NULL DEFAULT 0,
    cancel_requested INTEGER NOT NULL DEFAULT 0,
    created_at_ms INTEGER NOT NULL,
    updated_at_ms INTEGER NOT NULL,
    started_at_ms INTEGER,
    finished_at_ms INTEGER,
    last_error TEXT
);

CREATE TABLE IF NOT EXISTS job_items (
    job_id TEXT NOT NULL,
    item_index INTEGER NOT NULL,
    kind TEXT NOT NULL,
    track_id TEXT,
    blob_id TEXT,
    state TEXT NOT NULL,
    received_bytes INTEGER,
    total_bytes INTEGER,
    temp_path TEXT,
    final_path TEXT,
    attempts INTEGER NOT NULL DEFAULT 0,
    last_error TEXT,
    updated_at_ms INTEGER NOT NULL,
    PRIMARY KEY (job_id, item_index),
    FOREIGN KEY (job_id) REFERENCES jobs(id) ON DELETE CASCADE
);

CREATE INDEX IF NOT EXISTS idx_jobs_state_priority ON jobs(state, priority, created_at_ms);
CREATE INDEX IF NOT EXISTS idx_job_items_job_state ON job_items(job_id, state);
```

Suggested job states:

- `queued`
- `running`
- `waiting_for_connection`
- `paused`
- `completed`
- `failed`
- `cancelled`

Suggested job kinds:

- `initial_database_fetch`
- `metadata_sync`
- `download_tracks`
- `download_artwork`

Suggested item states:

- `queued`
- `running`
- `completed`
- `missing_remote`
- `failed`
- `cancelled`

Add catalog methods in a new file:

- `crates/tape-catalog/src/jobs.rs`

Expose methods such as:

```rust
pub async fn insert_job(&self, job: JobRecord, items: Vec<JobItemRecord>) -> Result<(), CatalogError>;
pub async fn next_runnable_job(&self) -> Result<Option<JobRecord>, CatalogError>;
pub async fn list_incomplete_jobs(&self) -> Result<Vec<JobRecord>, CatalogError>;
pub async fn list_job_items(&self, job_id: &JobId) -> Result<Vec<JobItemRecord>, CatalogError>;
pub async fn update_job_state(&self, job_id: &JobId, state: JobState, error: Option<String>) -> Result<(), CatalogError>;
pub async fn update_job_item_progress(&self, job_id: &JobId, item_index: u32, update: JobItemUpdate) -> Result<(), CatalogError>;
pub async fn request_cancel_job(&self, job_id: &JobId) -> Result<(), CatalogError>;
```

Keep job state local. Do not write jobs into the replicated `operations` table.

## Transfer Queue

Add:

- `crates/tape-app/src/transfers.rs`

Suggested trait:

```rust
pub trait TransferQueue: Send + Sync {
    fn subscribe(&self) -> broadcast::Receiver<TransferEvent>;

    fn enqueue_initial_database_fetch<'a>(
        &'a self,
        peer: PairedPeer,
    ) -> AppFuture<'a, Result<JobId, AppError>>;

    fn enqueue_track_downloads<'a>(
        &'a self,
        peer: PairedPeer,
        track_ids: Vec<TrackId>,
    ) -> AppFuture<'a, Result<JobId, AppError>>;

    fn cancel<'a>(
        &'a self,
        job_id: JobId,
    ) -> AppFuture<'a, Result<(), AppError>>;
}
```

Suggested events:

```rust
pub enum TransferEvent {
    JobQueued(JobSnapshot),
    JobStarted(JobSnapshot),
    JobProgress(JobSnapshot),
    JobWaitingForConnection(JobSnapshot),
    JobCompleted(JobSnapshot),
    JobFailed(JobSnapshot),
    JobCancelled(JobSnapshot),
}
```

The concrete queue should:

- persist jobs and items before starting network work;
- process queued jobs on a background worker;
- use `ConnectionService` for DB and blob fetches;
- stop quickly if `cancel_requested` becomes true;
- mark current job `waiting_for_connection` when connection fails;
- resume incomplete jobs when the connection service reports the peer as `Available`;
- publish progress events after each item and when byte progress is available;
- update `blob_cache` as tracks move through `Downloading`, `Present`, or `Missing`.

First implementation scope:

- Resume downloads at file/item granularity.
- Do not claim partial-file resume until the protocol supports range/chunk fetches.
- Keep per-byte progress for database fetch because it already has streaming progress.
- For blob fetches, emit item progress after each track until the protocol is improved.

Future protocol improvement:

- Replace base64 whole-blob JSON responses with a streaming or chunked blob protocol.
- Store `received_bytes`, `total_bytes`, and temp paths for true partial resume.

## Initial Database Fetch As A Barrier Job

The pairing/connect flow currently fetches and imports the database inline in `submit_pairing_code`.

Change it so accepted pairing enqueues an `initial_database_fetch` job.

Required behavior:

1. Pairing succeeds and returns `PairedPeer`.
2. Persist or stage peer identity enough that the job can run.
3. Enqueue `initial_database_fetch`.
4. UI enters `Syncing` or setup-importing state.
5. The transfer queue downloads DB to `AppStorage::incoming_database_download_path`.
6. File is fsynced by `ConnectionService::fetch_database`.
7. Transfer queue promotes incoming DB with `AppStorage::promote_incoming_database_for_import`.
8. Catalog ingests the promoted DB.
9. Known peer is persisted.
10. Temporary files are cleaned.
11. Job is marked `completed`.
12. Only now may the app enter connected library state.

If cancelled:

- set job `cancelled`;
- cleanup staging files;
- keep the app in onboarding/connect flow;
- do not ingest a partial DB.

If failed because peer is offline:

- set job `waiting_for_connection`;
- show offline status through connection events;
- resume automatically when the peer becomes available.

If failed because DB ingest failed:

- set job `failed`;
- preserve failed artifacts as current code does for debugging;
- show error in `ReplicationViewModel`.

## Download Batch Semantics

For `download_tracks`:

- create one job for the user action;
- create one item per track/blob;
- mark all non-local requested blobs as `BlobCacheStatus::Downloading`;
- skip already-present blobs and mark their items `completed`;
- on missing remote blob, mark item `missing_remote` and blob cache `Missing`;
- continue after item-level missing errors;
- stop and wait for connection on connection errors;
- publish progress after every item.

For 1,000 files, the UI should see one stable task id with progress like:

```text
317 / 1000 tracks
Downloaded 290, already present 27, missing 0
```

Do not create 1,000 UI tasks.

## View Model Projection

Keep the current UI-facing model unless it becomes insufficient:

- `crates/tape-app/src/view_models/replication.rs`
- `crates/tape-app/src/view_models/replication_task.rs`
- `crates/tape-app/src/view_models/peer.rs`
- `crates/tape-mobile-bridge/src/dto/replication.rs`
- `apps/mobile/src/tape/types.ts`

The app controller should project:

- connection snapshots into `ReplicationViewModel.peers`;
- transfer/sync jobs into `ReplicationViewModel.active_tasks`;
- connection/job errors into `ReplicationViewModel.last_error`;
- setup DB job into `connect.phase` and `connect.message`.

Do not let React Native, Android/Kotlin, or desktop UI invent independent download state. They should consume the same replication/task view.

## Controller Migration

Files:

- `crates/tape-app/src/controller/mod.rs`
- `crates/tape-app/src/controller/commands.rs`
- `crates/tape-app/src/controller/replication.rs`

Add controller events:

```rust
Connection(ConnectionEvent),
Transfer(TransferEvent),
Sync(SyncEvent),
```

In `AppController::bootstrap`:

- subscribe to connection events;
- subscribe to transfer queue events;
- subscribe to sync engine events;
- restore known peers from catalog;
- register known peers with connection service;
- let connection service own heartbeat/probing.

Remove or reduce direct peer probing in:

- `refresh_peer_status`
- `refresh_all_peer_statuses`
- `start_download_from_main_node`

Commands should become thin:

- `DownloadTrackFromMainNode` -> enqueue transfer job.
- `DownloadTracksFromMainNode` -> enqueue transfer job.
- `SyncLibrary` -> request sync job.
- `SyncAllLibraries` -> request sync jobs.
- `SubmitPairingCode` -> pair, then enqueue initial DB job.

## Retry Policy

Use a simple policy first:

- request connect/probe timeout: 2 seconds;
- regular protocol request timeout: 10 seconds;
- database/blob transfer timeout: longer and reset on progress;
- retry delays: 1s, 2s, 5s, 10s, 30s, then cap at 60s;
- reset attempts after a successful request;
- do not spin while offline; wait for connection event or heartbeat probe.

Jobs should persist attempts. The app must survive restart and resume incomplete jobs.

## Cancellation

Cancellation must be cooperative:

- `TransferQueue::cancel(job_id)` sets `cancel_requested = 1`.
- Worker checks cancellation before each item and between transfer chunks/progress callbacks.
- For current whole-blob fetch, cancellation may only take effect between files.
- For database fetch, cancellation should stop at progress boundaries if possible.
- Cancelled jobs should cleanup temp files.
- Cancelled initial DB fetch must keep onboarding incomplete.

## What Not To Do

- Do not store raw SQL in operation payloads.
- Do not put jobs or download progress in the replicated `operations` table.
- Do not let sync or downloads construct `TcpJsonTransport` directly after the connection layer exists.
- Do not keep peer reachability as a UI-only or controller-only state.
- Do not make Android/Kotlin own the authoritative download queue.
- Do not store long-running download state only in React Native state.
- Do not create one UI task per track for large downloads.
- Do not mark a peer connected only because it is paired.
- Do not move forward after initial DB fetch until download, fsync, promotion, ingest, and known-peer persistence all complete.

## Suggested Implementation Slices

### Slice 1: Connection Service Skeleton

- Add `tape-app::connection` types and trait.
- Add `RustConnectionService`.
- Move peer probe through the connection service.
- Inject connection via `AppShellServices`.
- Subscribe controller to `ConnectionEvent`.
- Keep existing downloads/sync behavior otherwise.
- Verify connection status appears through existing `ReplicationViewModel.peers`.

### Slice 2: Catalog Operation Events And Manual Sync

- Add `Catalog::subscribe_operations`.
- Add `tape-app::sync`.
- Wire `SyncLibrary` and `SyncAllLibraries` to actual metadata sync through `ConnectionService`.
- Add debounced sync trigger from local operations.
- Verify tag creation, tag assignment, and listening metrics enqueue/request sync.

### Slice 3: Durable Job Tables And Transfer Queue

- Add `jobs` and `job_items` tables.
- Add catalog job APIs.
- Add `TransferQueue`.
- Update download commands to enqueue jobs.
- Publish item-level progress into `ReplicationViewModel.active_tasks`.
- Resume incomplete jobs on startup.

### Slice 4: Initial DB Fetch As Barrier Job

- Refactor pairing flow to enqueue `initial_database_fetch`.
- Keep onboarding blocked until job completes.
- Add cancellation/failure handling for setup.
- Preserve failed DB artifacts on ingest failure.

### Slice 5: Mobile UI And Native Notification

- Implement or finish `agent_tasks/mobile-connection-download-progress.md`.
- Use `snapshot.replication` as source of truth.
- Optionally add Android notification driven by the same transfer events/task id.

### Slice 6: Better Blob Protocol

- Replace base64 whole-blob JSON fetch with streaming/chunked blob transfer.
- Add byte progress and partial file resume.
- Keep `ConnectionService` API stable if possible.

## Verification

Run relevant checks after each slice:

```bash
cargo test -p tape-catalog
cargo test -p tape-replication
cargo test -p tape-app
cargo check -p tape-mobile-bridge
cd apps/mobile && bunx tsc --noEmit
cd apps/mobile && bun run lint
```

Manual verification:

1. Pair a mobile device with a desktop main node.
2. Confirm initial DB fetch is visible as a running task.
3. Kill the main node during DB fetch.
4. Confirm connection status changes to offline and setup does not continue.
5. Restart main node.
6. Confirm DB fetch resumes or restarts safely and setup completes only after ingest.
7. Trigger a large track download.
8. Confirm one stable task shows item progress.
9. Kill the main node mid-download.
10. Confirm task moves to waiting/offline without losing completed files.
11. Restart main node.
12. Confirm download resumes incomplete items.
13. Confirm completed tracks become local in library rows.
14. Create a tag, add a track to it, and play a track long enough to record listening time.
15. Confirm local operations trigger metadata sync when the peer is reachable.


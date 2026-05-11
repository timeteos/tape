# Multi-library storage refactor

Goal: make one device own a small registry database plus one catalog database per library.

The app still operates on one active library at a time. Switching libraries should tear down or rebuild the active catalog/playback/replication services rather than making every subsystem multi-tenant internally.

## Current state

Done:
- `tape-app` now uses the target structure: `app.rs`, `api/`, `controllers/`, `view_models/`, `lib.rs`.
- Subsystem traits live outside `tape-app`:
  - `tape-catalog::CatalogService`
  - `tape-playback::PlaybackService`
  - `tape-replication::{ConnectionService, MetadataSyncService, BlobTransferService, ReplicationService}`
  - `tape-storage::TapeStorage`
- Concrete implementations are assembled in `crates/tape-app/src/app.rs`.
- `tape-app` commands are intent-based. Sync/download commands do not accept a peer.
- `tape-storage` owns device-level storage concerns:
  - base registry DB initialization
  - configured libraries
  - selected library
  - selecting the active library
  - persisting the node list for each library
  - shared blob root
  - shared artwork cache
  - temporary DB import staging
  - file metadata
- `tape-catalog` is back to representing one library catalog DB.
- `tape-catalog::CatalogService` exposes `local_storage_bytes()` as the app-facing read model for local storage usage.
- `tape-replication` advertises active library metadata during discovery/pairing:
  - library id
  - library name
  - origin/main node id
  - created-at timestamp
- App startup now has an explicit root state:
  - `StartupState::Empty` when the device registry has no configured libraries
  - `StartupState::Full(AppViewModel)` when an active library catalog is open
- A configured library with zero tracks is not a startup-empty state. It is represented as normal `LibraryData::Track(TrackData { total_count: 0, rows: [] })`.

## Storage model

Each device should have `N + 1` SQLite databases:

- one device registry DB, created/opened at app startup
- one catalog DB per library

The registry DB is owned by `tape-storage`, not `tape-catalog`.

Initial registry schema:

```sql
CREATE TABLE libraries (
    id TEXT PRIMARY KEY,
    created_at_unix_ms INTEGER NOT NULL,
    label TEXT NOT NULL,
    db_path TEXT NOT NULL,
    selected INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE library_nodes (
    library_id TEXT NOT NULL,
    node_id TEXT NOT NULL,
    name TEXT NOT NULL,
    last_synced_unix_ms INTEGER,
    PRIMARY KEY (library_id, node_id),
    FOREIGN KEY (library_id) REFERENCES libraries(id) ON DELETE CASCADE
);
```

Current Rust storage types:

```rust
pub struct Library {
    pub id: Uuid,
    pub created_at_unix_ms: i64,
    pub label: String,
    pub nodes: Vec<LibraryNode>,
    pub db_path: PathBuf,
    pub selected: bool,
}

pub struct LibraryNode {
    pub node_id: NodeId,
    pub name: String,
    pub last_synced_unix_ms: Option<i64>,
}
```

Current storage trait:

```rust
pub trait TapeStorage: Send + Sync {
    fn library(&self) -> Option<Library>;
    fn libraries(&self) -> Vec<Library>;
    fn catalog_db_path(&self) -> Option<PathBuf>;
    fn blob_root(&self) -> PathBuf;
    fn artwork_cache_dir(&self) -> PathBuf;

    fn incoming_database_download_path<'a>(&'a self)
        -> StorageFuture<'a, Result<PathBuf, CatalogError>>;

    fn promote_incoming_database_for_import<'a>(&'a self, incoming_path: PathBuf)
        -> StorageFuture<'a, Result<ImportReadyDatabase, CatalogError>>;

    fn cleanup_temporary_database_artifacts<'a>(&'a self, paths: Vec<PathBuf>)
        -> StorageFuture<'a, Result<(), CatalogError>>;

    fn add_library<'a>(&'a self, library: Library)
        -> StorageFuture<'a, Result<PathBuf, CatalogError>>;

    fn select_library<'a>(&'a self, library_id: Uuid)
        -> StorageFuture<'a, Result<Library, CatalogError>>;

    fn update_library_nodes<'a>(&'a self, library_id: Uuid, nodes: Vec<LibraryNode>)
        -> StorageFuture<'a, Result<(), CatalogError>>;

    fn file_metadata<'a>(&'a self, path: PathBuf)
        -> StorageFuture<'a, Result<StorageFileMetadata, CatalogError>>;
}
```

The import-staging methods remain on `TapeStorage` because initial pairing downloads a remote DB file before catalog ingestion.

## App model

`TapeApp` should eventually hold an explicit active-library runtime:

```rust
struct TapeApp {
    storage: Arc<dyn TapeStorage>,
    playback: Arc<dyn PlaybackService>,
    active_library: ActiveLibrary,
}

struct ActiveLibrary {
    library: Library,
    catalog: Arc<dyn CatalogService>,
    replication: Arc<dyn ReplicationService>,
}
```

For now, `TapeApp::open` uses `TapeStorage::library()` and opens exactly one catalog DB.
If the registry has no configured libraries, `TapeApp::open` initializes device storage and returns `StartupState::Empty` without starting a catalog controller.

Next app changes:
- Add an app command to switch active library by `Uuid`.
- Add an app command to create/register a library.
- On switch:
  - stop library-specific background tasks
  - open the selected catalog DB
  - rebuild playback, metadata sync, blob transfer and controller state for that library
  - republish all view models
- Keep shared storage paths (`blob_root`, `artwork_cache_dir`) device-level, not library-level.

## Library selector view

Add a view model surface for selecting libraries:

```rust
pub struct NodeView {
    pub name: String,
    pub last_synced_unix_ms: Option<i64>,
}

pub struct LibraryView {
    pub id: Uuid,
    pub created_at_unix_ms: i64,
    pub label: String,
    pub nodes: Vec<NodeView>,
    pub db_path: String,
    pub stored_locally_mb: f32,
    pub selected: bool,
}
```

`stored_locally_mb` should come from the active or target catalog DB. First implementation can use a catalog query over blob cache / downloaded tracks. Longer term this should be a materialized catalog read model because the selector may show many libraries.

Required additions:
- `LibrarySelectorViewModel`
- `TapeApp::library_selector_view`
- `TapeApp::subscribe_library_selector`
- `AppCommand::SwitchLibrary(Uuid)`
- `AppCommand::AddLibrary { label, db_path, nodes }`

## Crate responsibilities

- `tape-core`
  - shared IDs and protocol-safe DTOs
  - candidate future move: `LibraryId` newtype if we stop exposing raw `Uuid`

- `tape-storage`
  - device registry DB
  - library records and selected library
  - shared file roots
  - temporary DB staging
  - file metadata

- `tape-catalog`
  - one library catalog DB
  - library tracks, tags, blob cache, operation log
  - catalog read models and optimization targets

- `tape-replication`
  - peer discovery/pairing
  - library metadata advertisement for discovery and pairing
  - connection service
  - metadata sync
  - blob/artwork transfer
  - source-peer selection for sync/download

- `tape-app`
  - active-library orchestration
  - command handling
  - view model projection
  - service construction only in `app.rs`

## Implementation order

1. Finish storage extraction and keep existing single-library behavior green. Done.
2. Add storage APIs for selecting a library and updating nodes. Done.
3. Add `CatalogService` queries for local stored size. Done.
4. Add library metadata advertisement to discovery/pairing. Done.
5. Add explicit `StartupState` and remove startup-empty/error handling from `LibraryData`. Done.
6. Add `LibrarySelectorViewModel` and publish it from `tape-app`.
7. Add commands to create/register the first library from the empty startup state.
8. Add `SwitchLibrary(Uuid)` command and active-library rebuild.
9. Add UI/mobile library selector wiring.

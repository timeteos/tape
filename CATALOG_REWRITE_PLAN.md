# Catalog Rewrite Plan

## Goal

Rewrite the catalog/storage layer around a clean async `tape-catalog` API backed by normalized SQL projection tables.

The app should interact with business objects from `tape-core` through async methods exposed by `tape-catalog`. The app should not know about SQL, table names, libsql rows, operation-log internals, or storage migrations.

This rewrite may replace most of the current `tape-store` and `tape-catalog` internals. Prefer a clear design over preserving the existing JSON-state shortcut.

## Target Crate Boundary

### `tape-core`

Pure domain crate.

Responsibilities:

- Define stable business objects.
- Define IDs and operation payloads.
- Define query description types if they are part of app/catalog language.
- No SQL.
- No async.
- No libsql.
- No tokio.

Expected files:

```text
crates/tape-core/src/
  lib.rs
  ids.rs
  track.rs
  tag.rs
  album.rs
  artist.rs
  operation.rs
  query.rs
  clock.rs
  tracklist.rs
  feistel.rs
```

`lib.rs` should only re-export modules and contain minimal glue. Avoid large 1k LoC files.

### `tape-catalog`

Catalog implementation crate.

Responsibilities:

- Own the async public catalog API used by `tape-app`, `tape-import`, `tape-playback`, and `tape-replication`.
- Own libsql connection setup.
- Own migrations and schema creation.
- Own SQL query generation.
- Own operation-log persistence.
- Own normalized projection table writes.
- Own projection reads for tracks, albums, artists, and tags.
- Own import/export/dump support.
- Eventually own sync-facing catalog methods.

Expected files:

```text
crates/tape-catalog/src/
  lib.rs
  catalog.rs
  error.rs
  db.rs
  migration.rs
  transaction.rs
  operation_log.rs
  dump.rs
  sync.rs
  projections/
    mod.rs
    tracks.rs
    tags.rs
    albums.rs
    artists.rs
    blobs.rs
    replication.rs
  queries/
    mod.rs
    tracks.rs
    albums.rs
    artists.rs
    tags.rs
    sql.rs
  commands/
    mod.rs
    tracks.rs
    albums.rs
    artists.rs
    tags.rs
```

`lib.rs` should export the public API and remain small.

### `tape-store`

Preferred outcome: remove this crate.

If removing it immediately causes too much churn, keep it temporarily as a compatibility shell, but do not add new design there. The target state is:

```text
tape-core
  domain types

tape-catalog
  async catalog API + SQL persistence
```

## Public API Shape

The app should use `Catalog` or `CatalogEngine` directly.

Suggested construction:

```rust
let catalog = Catalog::open(CatalogConfig {
    db_path,
    device_id,
    node_id,
})
.await?;
```

Required properties:

- `Catalog` must be `Send + Sync`.
- Public async methods must return `Send` futures so they can run cleanly on the app's tokio runtime.
- Long-running import/sync methods should report progress through explicit async events or callbacks later. Do not hide blocking work inside UI-facing calls.

Suggested top-level API:

```rust
impl Catalog {
    pub async fn open(config: CatalogConfig) -> Result<Self, CatalogError>;
    pub fn device_id(&self) -> &DeviceId;
    pub fn node_id(&self) -> &NodeId;

    pub async fn tracks(&self, query: TrackQuery) -> Result<Vec<Track>, CatalogError>;
    pub async fn track(&self, id: &TrackId) -> Result<Option<Track>, CatalogError>;
    pub async fn albums(&self, query: AlbumQuery) -> Result<Vec<Album>, CatalogError>;
    pub async fn album_groups(&self, query: AlbumGroupQuery) -> Result<Vec<AlbumGroup>, CatalogError>;
    pub async fn artists(&self, query: ArtistQuery) -> Result<Vec<Artist>, CatalogError>;
    pub async fn tags(&self, query: TagQuery) -> Result<Vec<Tag>, CatalogError>;

    pub async fn add_track(&self, input: AddTrack) -> Result<TrackId, CatalogError>;
    pub async fn update_track(&self, id: &TrackId, patch: TrackPatch) -> Result<(), CatalogError>;
    pub async fn delete_track(&self, id: &TrackId) -> Result<(), CatalogError>;

    pub async fn add_album(&self, input: AddAlbum) -> Result<AlbumId, CatalogError>;
    pub async fn update_album(&self, id: &AlbumId, patch: AlbumPatch) -> Result<(), CatalogError>;
    pub async fn delete_album(&self, id: &AlbumId) -> Result<(), CatalogError>;

    pub async fn add_tag(&self, input: AddTag) -> Result<TagId, CatalogError>;
    pub async fn update_tag(&self, id: &TagId, patch: TagPatch) -> Result<(), CatalogError>;
    pub async fn delete_tag(&self, id: &TagId) -> Result<(), CatalogError>;
    pub async fn add_tag_to_track(&self, track_id: &TrackId, tag_id: &TagId) -> Result<(), CatalogError>;
    pub async fn remove_tag_from_track(&self, track_id: &TrackId, tag_id: &TagId) -> Result<(), CatalogError>;

    pub async fn export_dump(&self) -> Result<CatalogDump, CatalogError>;
    pub async fn import_dump(&self, dump: CatalogDump) -> Result<ImportSummary, CatalogError>;

    pub async fn local_operations(&self) -> Result<Vec<Operation>, CatalogError>;
    pub async fn apply_remote_operations(&self, operations: Vec<Operation>) -> Result<ApplySummary, CatalogError>;
}
```

The exact naming can change, but the public shape must stay clear: business commands, business queries, dump/import, and sync-facing operation methods.

## Business Types

Each major business type must have its own file in `tape-core`.

### Track

Suggested fields:

```rust
pub struct Track {
    pub id: TrackId,
    pub blob_id: Option<BlobId>,
    pub file_path: Option<PathBuf>,
    pub title: String,
    pub artist_id: Option<ArtistId>,
    pub album_id: Option<AlbumId>,
    pub track_number: Option<u32>,
    pub disc_number: Option<u32>,
    pub duration_seconds: Option<u32>,
    pub cover_art: Option<BlobId>,
    pub source: TrackSource,
    pub tags: Vec<TagId>,
    pub listen_count: u64,
    pub listening_seconds: u64,
}
```

Do not make `Track` generate SQL.

### Tag

Suggested fields:

```rust
pub struct Tag {
    pub id: TagId,
    pub name: String,
    pub sort_by: TagSortMode,
}
```

### Album

Suggested fields:

```rust
pub struct Album {
    pub id: AlbumId,
    pub title: String,
    pub artist_id: Option<ArtistId>,
    pub year: Option<i32>,
    pub cover_art: Option<BlobId>,
}
```

### Artist

Suggested fields:

```rust
pub struct Artist {
    pub id: ArtistId,
    pub name: String,
    pub sort_name: String,
}
```

## Query API

Use typed query descriptions. Do not use closures that pretend to be SQL.

Avoid this:

```rust
Tracks::select().filter(|track| track.tags.contains(&tag_id))
```

Rust closures cannot be inspected and converted to SQL unless the closure operates on a custom expression DSL. That adds complexity without much benefit.

Prefer this:

```rust
catalog
    .tracks(
        TrackQuery::new()
            .filter(TrackFilter::has_tag(tag_id))
            .sort([TrackSort::Artist, TrackSort::Album, TrackSort::Title])
            .limit(100),
    )
    .await?;
```

Required track filters:

- `TrackFilter::all()`
- `TrackFilter::id(TrackId)`
- `TrackFilter::has_tag(TagId)`
- `TrackFilter::has_any_tag(Vec<TagId>)`
- `TrackFilter::has_all_tags(Vec<TagId>)`
- `TrackFilter::album(AlbumId)`
- `TrackFilter::artist(ArtistId)`
- `TrackFilter::text(String)`
- `TrackFilter::and(Vec<TrackFilter>)`
- `TrackFilter::or(Vec<TrackFilter>)`

Required track sorts:

- `TrackSort::Title`
- `TrackSort::Album`
- `TrackSort::Artist`
- `TrackSort::TrackNumber`
- `TrackSort::RecentlyAdded`

Required pagination:

- `limit`
- `offset` for first slice
- cursor/keyset pagination later for large libraries

Album grouping should be a first-class query, not a `Vec<Track>` post-processing step.

```rust
catalog
    .album_groups(
        AlbumGroupQuery::new()
            .tracks_matching(TrackFilter::has_tag(tag_id))
            .sort([AlbumSort::Artist, AlbumSort::Year, AlbumSort::Title])
            .limit(50),
    )
    .await?;
```

`AlbumGroup` should be immediately usable by the app's album view model:

```rust
pub struct AlbumGroup {
    pub album_id: Option<AlbumId>,
    pub title: String,
    pub artist_id: Option<ArtistId>,
    pub artist_name: Option<String>,
    pub year: Option<i32>,
    pub cover_art: Option<BlobId>,
    pub track_count: u32,
    pub total_duration_seconds: Option<u32>,
}
```

## SQL Schema

Replace the singleton JSON `catalog_state` read model with normalized projection tables.

Required tables:

```sql
CREATE TABLE schema_meta (
    key TEXT PRIMARY KEY,
    value TEXT NOT NULL
);

CREATE TABLE operations (
    device_id TEXT NOT NULL,
    sequence INTEGER NOT NULL,
    timestamp_ms INTEGER NOT NULL,
    payload TEXT NOT NULL,
    PRIMARY KEY (device_id, sequence)
);

CREATE TABLE tracks (
    id TEXT PRIMARY KEY,
    blob_id TEXT,
    file_path TEXT,
    title TEXT NOT NULL,
    artist_id TEXT,
    album_id TEXT,
    track_number INTEGER,
    disc_number INTEGER,
    duration_seconds INTEGER,
    cover_art_blob_id TEXT,
    source_kind TEXT NOT NULL,
    source_payload TEXT,
    listen_count INTEGER NOT NULL DEFAULT 0,
    listening_seconds INTEGER NOT NULL DEFAULT 0,
    created_at_ms INTEGER NOT NULL,
    updated_at_ms INTEGER NOT NULL
);

CREATE TABLE tags (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    sort_by TEXT NOT NULL DEFAULT 'track',
    created_at_ms INTEGER NOT NULL,
    updated_at_ms INTEGER NOT NULL
);

CREATE TABLE track_tags (
    track_id TEXT NOT NULL,
    tag_id TEXT NOT NULL,
    created_at_ms INTEGER NOT NULL,
    PRIMARY KEY (track_id, tag_id),
    FOREIGN KEY (track_id) REFERENCES tracks(id) ON DELETE CASCADE,
    FOREIGN KEY (tag_id) REFERENCES tags(id) ON DELETE CASCADE
);

CREATE TABLE albums (
    id TEXT PRIMARY KEY,
    title TEXT NOT NULL,
    artist_id TEXT,
    year INTEGER,
    cover_art_blob_id TEXT,
    created_at_ms INTEGER NOT NULL,
    updated_at_ms INTEGER NOT NULL
);

CREATE TABLE artists (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    sort_name TEXT NOT NULL,
    created_at_ms INTEGER NOT NULL,
    updated_at_ms INTEGER NOT NULL
);

CREATE TABLE blob_cache (
    blob_id TEXT PRIMARY KEY,
    status TEXT NOT NULL,
    local_path TEXT,
    size_bytes INTEGER,
    updated_at_ms INTEGER NOT NULL
);

CREATE TABLE replication_state (
    peer_node_id TEXT PRIMARY KEY,
    payload TEXT NOT NULL
);
```

Required indexes:

```sql
CREATE INDEX idx_track_tags_tag_track ON track_tags(tag_id, track_id);
CREATE INDEX idx_tracks_album ON tracks(album_id);
CREATE INDEX idx_tracks_artist ON tracks(artist_id);
CREATE INDEX idx_tracks_artist_album ON tracks(artist_id, album_id);
CREATE INDEX idx_tracks_title ON tracks(title);
CREATE INDEX idx_albums_artist_year ON albums(artist_id, year);
CREATE INDEX idx_artists_sort_name ON artists(sort_name);
CREATE INDEX idx_operations_timestamp ON operations(timestamp_ms);
```

Use `TEXT` IDs, not local integer IDs, for replicated entities. Local integer IDs collide across devices. `TrackId`, `TagId`, `AlbumId`, and `ArtistId` must remain globally unique strings.

## Operation Log and Projection Writes

The operation log remains the canonical sync history.

Every local mutation should:

1. Build an `Operation`.
2. Validate the operation.
3. Start one SQL transaction.
4. Insert the operation into `operations`.
5. Apply the operation to normalized projection tables.
6. Commit.

Every remote sync apply should:

1. Start one SQL transaction or bounded batch transactions.
2. Deduplicate operations by `(device_id, sequence)`.
3. Validate causality/version-vector requirements.
4. Insert missing operations into `operations`.
5. Apply each operation to normalized projection tables.
6. Commit.

Do not rewrite one large `catalog_state` JSON blob per operation.

## Materialized View Strategy

The normalized tables are the materialized view.

The app should never need to load the full catalog just to display one screen. Queries must translate filters, sorting, grouping, and pagination into SQL.

Examples:

Track selection by tag:

```sql
SELECT tracks.*
FROM tracks
JOIN track_tags ON track_tags.track_id = tracks.id
WHERE track_tags.tag_id = ?1
ORDER BY tracks.title
LIMIT ?2 OFFSET ?3;
```

Track selection by album:

```sql
SELECT tracks.*
FROM tracks
WHERE tracks.album_id = ?1
ORDER BY tracks.disc_number, tracks.track_number, tracks.title
LIMIT ?2 OFFSET ?3;
```

Album groups matching a track filter:

```sql
SELECT
    albums.id,
    albums.title,
    artists.id,
    artists.name,
    albums.year,
    albums.cover_art_blob_id,
    COUNT(tracks.id) AS track_count,
    SUM(tracks.duration_seconds) AS total_duration_seconds
FROM albums
LEFT JOIN artists ON artists.id = albums.artist_id
JOIN tracks ON tracks.album_id = albums.id
/* optional joins for tag filters */
GROUP BY albums.id
ORDER BY artists.sort_name, albums.year, albums.title
LIMIT ?1 OFFSET ?2;
```

## Dump and Import

Add a fast metadata dump format for initial device bootstrap.

Suggested type:

```rust
pub struct CatalogDump {
    pub format_version: u32,
    pub exported_at_ms: i64,
    pub node_id: NodeId,
    pub operations: Vec<Operation>,
    pub tracks: Vec<Track>,
    pub tags: Vec<Tag>,
    pub albums: Vec<Album>,
    pub artists: Vec<Artist>,
    pub track_tags: Vec<TrackTag>,
}
```

Initial implementation can dump JSON.

Import should:

1. Start a transaction.
2. Insert missing operations.
3. Upsert projection rows.
4. Commit.
5. Return counts for inserted/updated/skipped rows.

Later, sync can choose between:

- operation-only sync for incremental updates;
- dump import for first pairing/bootstrap;
- compressed snapshot plus operation tail for large libraries.

## Sync Integration

Keep sync possible, but do not let it block the storage rewrite.

Minimum sync-facing API needed by `tape-replication`:

```rust
impl Catalog {
    pub async fn all_operations(&self) -> Result<Vec<Operation>, CatalogError>;
    pub async fn contains_operation(&self, op_id: &OpId) -> Result<bool, CatalogError>;
    pub async fn apply_remote_operation(&self, operation: Operation) -> Result<ApplyOutcome, CatalogError>;
    pub async fn apply_remote_operations(&self, operations: Vec<Operation>) -> Result<ApplySummary, CatalogError>;
}
```

After the rewrite, update replication code so it depends on `tape_catalog::Catalog`, not `CatalogEngine<Store>` or `tape_store::CatalogStore`.

## App Integration Requirements

Update `tape-app` to use only the public `tape-catalog` API.

Required app-facing reads:

- Library track rows should come from paginated `TrackQuery`.
- Album view should come from `AlbumGroupQuery`, not full-track post-processing.
- Artist view should come from `ArtistQuery` or `ArtistGroupQuery`.
- Tag filtering should use SQL-backed filters.
- Search should use SQL-backed text filters.
- Library info should use count queries, not full catalog snapshots.

The app should not import `tape-store`.

## Playback Integration

Playback needs track lookup and local blob/cache resolution.

Required API:

```rust
impl Catalog {
    pub async fn playback_track(&self, track_id: &TrackId) -> Result<Option<TrackPlaybackView>, CatalogError>;
    pub async fn blob_entry(&self, blob_id: &BlobId) -> Result<Option<BlobCacheEntry>, CatalogError>;
    pub async fn upsert_blob_entry(&self, entry: BlobCacheEntry) -> Result<(), CatalogError>;
}
```

If `tape-playback` currently expects a trait, either:

- implement that trait for `Catalog`; or
- replace the trait with direct catalog calls if that simplifies the dependency graph.

## Error Handling

Use one public `CatalogError`.

Suggested files:

```text
crates/tape-catalog/src/error.rs
```

Suggested shape:

```rust
pub enum CatalogError {
    Database(String),
    Migration(String),
    InvalidInput(String),
    NotFound(String),
    Conflict(String),
    MissingDependencies { operation_id: OpId, message: String },
    Serialization(String),
}
```

Do not leak `libsql::Error` through the public API.

## Concurrency

`Catalog` should be cloneable and internally hold shared state.

Suggested shape:

```rust
pub struct Catalog {
    inner: Arc<CatalogInner>,
}

struct CatalogInner {
    device_id: DeviceId,
    node_id: NodeId,
    connection: libsql::Connection,
    mutation_lock: tokio::sync::Mutex<()>,
}
```

Use `mutation_lock` for local and remote operations that mutate the operation log and projections. Reads should not take the mutation lock unless required by libsql behavior.

## Migration From Current Code

1. Add module files in `tape-core` and move domain definitions out of the current large `lib.rs`.
2. Add `Album`, `Artist`, `TrackTag`, query types, patch/input types, and dump types.
3. Build new `tape-catalog::Catalog` around libsql directly.
4. Add migrations for normalized tables.
5. Implement row mapping for `Track`, `Tag`, `Album`, `Artist`, and `AlbumGroup`.
6. Implement `TrackQuery` SQL generation.
7. Implement `AlbumQuery` and `AlbumGroupQuery` SQL generation.
8. Implement basic CRUD operations and make them write both `operations` and projection tables in one transaction.
9. Implement dump export/import.
10. Update `tape-app` to construct and use `Catalog`.
11. Update `tape-import` to use catalog CRUD or batch import APIs.
12. Update `tape-playback` to use catalog playback APIs.
13. Update `tape-replication` to use catalog operation APIs.
14. Remove `tape-store` from the workspace once no crate depends on it.

## Testing Requirements

Add tests in `tape-catalog`.

Required query tests:

- select all tracks with pagination;
- select tracks by one tag;
- select tracks by multiple tags with `has_any_tag`;
- select tracks by multiple tags with `has_all_tags`;
- select tracks by album;
- select tracks by artist;
- sort by title;
- sort by artist then album then title;
- text search does not load the whole catalog;
- album grouping returns album rows with track counts;
- album grouping honors track filters.

Required mutation tests:

- add track inserts operation and projection row;
- update track inserts operation and updates projection row;
- delete track inserts operation and removes projection row;
- add/update/delete album;
- add/update/delete tag;
- add/remove track tag updates `track_tags`;
- duplicate remote operation is ignored.

Required dump tests:

- export dump contains operations and projection rows;
- import dump into empty DB reconstructs queryable catalog;
- importing the same dump twice is idempotent.

Required sync-facing tests:

- `all_operations` returns operation log in stable order;
- `contains_operation` works by `(device_id, sequence)`;
- batch remote apply inserts operations and projections in one bounded transaction;
- failed remote apply rolls back the whole batch.

Required integration tests:

- app library rows can be built from `TrackQuery`;
- app album view can be built from `AlbumGroupQuery`;
- pairing metadata sync can refresh views without full JSON snapshot loading.

## Acceptance Criteria

The rewrite is done when:

- `tape-app` does not depend on `tape-store`.
- `tape-replication` does not depend on `tape-store`.
- `tape-playback` does not depend on `tape-store`, unless there is a deliberate playback-specific trait still needed.
- `tape-store` is removed from the workspace or reduced to a temporary unused compatibility crate.
- `tape-core/src/lib.rs` is small and module-oriented.
- `tape-catalog/src/lib.rs` is small and module-oriented.
- No catalog or store file is near 1k LoC.
- Tracks, tags, albums, artists, and track-tag relations are queryable through normalized SQL tables.
- UI reads use paginated/grouped SQL-backed catalog APIs.
- Local mutations write operation log and projections transactionally.
- Dump import can quickly bootstrap an empty DB from another device's metadata.
- Existing metadata sync still works or has a clearly marked follow-up task with minimal broken surface.

## Non-Goals For First Pass

- Do not build a general-purpose ORM.
- Do not support arbitrary Rust closure-to-SQL translation.
- Do not implement perfect full-text search unless easy. `LIKE` or simple normalized search columns are enough initially.
- Do not implement audio blob transfer in the catalog rewrite.
- Do not optimize every query upfront. Add the obvious indexes and measure later.
- Do not preserve the old singleton JSON `catalog_state` as the main read model.

## Design Rule

The core design rule for the rewrite:

```text
tape-core defines what the data means.
tape-catalog defines how the app works with that data.
SQL is an implementation detail inside tape-catalog.
```


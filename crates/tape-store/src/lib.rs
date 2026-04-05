#![allow(async_fn_in_trait)]

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use libsql::{Builder, Connection, params};
use serde::{Deserialize, Serialize};
use tape_core::{BlobId, CatalogError, CatalogState, NodeId, OpId, Operation, VersionVector};

const CURRENT_SCHEMA_VERSION: i64 = 3;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoreError {
    pub message: String,
}

impl StoreError {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

impl fmt::Display for StoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for StoreError {}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PersistOutcome {
    Applied,
    Duplicate,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct PeerReplicationState {
    pub peer_node_id: NodeId,
    pub last_known_remote_clock: VersionVector,
    pub last_sent_clock: VersionVector,
    pub last_sync_started_at_unix_ms: Option<i64>,
    pub last_sync_finished_at_unix_ms: Option<i64>,
    pub last_error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum BlobCacheStatus {
    Missing,
    Downloading,
    Present,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BlobCacheEntry {
    pub blob_id: BlobId,
    pub status: BlobCacheStatus,
    pub local_path: Option<PathBuf>,
    pub size_bytes: Option<u64>,
}

pub trait CatalogStore {
    async fn read_state(&self) -> Result<CatalogState, StoreError>;
    async fn all_operations(&self) -> Result<Vec<Operation>, StoreError>;
    async fn contains_op(&self, op_id: &OpId) -> Result<bool, StoreError>;
    async fn persist_applied(
        &self,
        operation: &Operation,
        state: &CatalogState,
    ) -> Result<PersistOutcome, StoreError>;
    async fn rebuild_state_from_journal(&self) -> Result<CatalogState, StoreError>;
    async fn read_replication_state(
        &self,
        peer_node_id: &NodeId,
    ) -> Result<Option<PeerReplicationState>, StoreError>;
    async fn list_replication_states(&self) -> Result<Vec<PeerReplicationState>, StoreError>;
    async fn write_replication_state(&self, state: &PeerReplicationState)
    -> Result<(), StoreError>;
}

pub trait BlobStore {
    async fn read_blob_entry(&self, blob_id: &BlobId)
    -> Result<Option<BlobCacheEntry>, StoreError>;
    async fn upsert_blob_entry(&self, entry: &BlobCacheEntry) -> Result<(), StoreError>;

    async fn has_blob(&self, blob_id: &BlobId) -> Result<bool, StoreError> {
        Ok(self
            .read_blob_entry(blob_id)
            .await?
            .is_some_and(|entry| entry.status == BlobCacheStatus::Present))
    }
}

#[derive(Debug, Default)]
pub struct InMemoryStore {
    inner: Mutex<InMemoryState>,
}

#[derive(Debug, Default)]
struct InMemoryState {
    operations: Vec<Operation>,
    seen_ops: BTreeSet<OpId>,
    state: CatalogState,
    replication_states: BTreeMap<NodeId, PeerReplicationState>,
    blobs: BTreeMap<BlobId, BlobCacheEntry>,
}

impl CatalogStore for InMemoryStore {
    async fn read_state(&self) -> Result<CatalogState, StoreError> {
        Ok(self.lock()?.state.clone())
    }

    async fn all_operations(&self) -> Result<Vec<Operation>, StoreError> {
        Ok(self.lock()?.operations.clone())
    }

    async fn contains_op(&self, op_id: &OpId) -> Result<bool, StoreError> {
        Ok(self.lock()?.seen_ops.contains(op_id))
    }

    async fn persist_applied(
        &self,
        operation: &Operation,
        state: &CatalogState,
    ) -> Result<PersistOutcome, StoreError> {
        let mut inner = self.lock()?;

        if !inner.seen_ops.insert(operation.id.clone()) {
            return Ok(PersistOutcome::Duplicate);
        }

        inner.operations.push(operation.clone());
        inner.state = state.clone();
        Ok(PersistOutcome::Applied)
    }

    async fn rebuild_state_from_journal(&self) -> Result<CatalogState, StoreError> {
        rebuild_catalog_state(&self.lock()?.operations)
    }

    async fn read_replication_state(
        &self,
        peer_node_id: &NodeId,
    ) -> Result<Option<PeerReplicationState>, StoreError> {
        Ok(self.lock()?.replication_states.get(peer_node_id).cloned())
    }

    async fn list_replication_states(&self) -> Result<Vec<PeerReplicationState>, StoreError> {
        Ok(self.lock()?.replication_states.values().cloned().collect())
    }

    async fn write_replication_state(
        &self,
        state: &PeerReplicationState,
    ) -> Result<(), StoreError> {
        self.lock()?
            .replication_states
            .insert(state.peer_node_id.clone(), state.clone());
        Ok(())
    }
}

impl BlobStore for InMemoryStore {
    async fn read_blob_entry(
        &self,
        blob_id: &BlobId,
    ) -> Result<Option<BlobCacheEntry>, StoreError> {
        Ok(self.lock()?.blobs.get(blob_id).cloned())
    }

    async fn upsert_blob_entry(&self, entry: &BlobCacheEntry) -> Result<(), StoreError> {
        self.lock()?
            .blobs
            .insert(entry.blob_id.clone(), entry.clone());
        Ok(())
    }
}

impl InMemoryStore {
    fn lock(&self) -> Result<std::sync::MutexGuard<'_, InMemoryState>, StoreError> {
        self.inner
            .lock()
            .map_err(|_| StoreError::new("in-memory store mutex poisoned"))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LibsqlStoreConfig {
    Local {
        path: PathBuf,
    },
    SyncedDatabase {
        path: PathBuf,
        url: String,
        auth_token: String,
    },
}

#[derive(Clone)]
pub struct LibsqlStore {
    connection: Connection,
}

impl LibsqlStore {
    pub async fn open(config: LibsqlStoreConfig) -> Result<Self, StoreError> {
        let database = match config {
            LibsqlStoreConfig::Local { path } => {
                create_parent_dir(&path)?;
                Builder::new_local(path)
                    .build()
                    .await
                    .map_err(libsql_error)?
            }
            LibsqlStoreConfig::SyncedDatabase {
                path,
                url,
                auth_token,
            } => {
                create_parent_dir(&path)?;
                Builder::new_synced_database(path, url, auth_token)
                    .build()
                    .await
                    .map_err(libsql_error)?
            }
        };

        let connection = database.connect().map_err(libsql_error)?;
        let store = Self { connection };
        store.init_schema().await?;
        Ok(store)
    }

    pub async fn schema_version(&self) -> Result<i64, StoreError> {
        self.read_schema_version().await
    }

    async fn init_schema(&self) -> Result<(), StoreError> {
        self.connection
            .execute_batch(
                r#"
                CREATE TABLE IF NOT EXISTS schema_meta (
                    key TEXT PRIMARY KEY,
                    value TEXT NOT NULL
                );
                "#,
            )
            .await
            .map_err(libsql_error)?;

        self.connection
            .execute(
                "INSERT OR IGNORE INTO schema_meta (key, value) VALUES ('schema_version', '0')",
                (),
            )
            .await
            .map_err(libsql_error)?;

        let current_version = self.read_schema_version().await?;
        if current_version > CURRENT_SCHEMA_VERSION {
            return Err(StoreError::new(format!(
                "store schema version {current_version} is newer than supported version {CURRENT_SCHEMA_VERSION}"
            )));
        }

        for next_version in (current_version + 1)..=CURRENT_SCHEMA_VERSION {
            self.apply_migration(next_version).await?;
            self.connection
                .execute(
                    "UPDATE schema_meta SET value = ?1 WHERE key = 'schema_version'",
                    params![next_version.to_string()],
                )
                .await
                .map_err(libsql_error)?;
        }

        Ok(())
    }

    async fn read_schema_version(&self) -> Result<i64, StoreError> {
        let mut rows = self
            .connection
            .query(
                "SELECT value FROM schema_meta WHERE key = 'schema_version'",
                (),
            )
            .await
            .map_err(libsql_error)?;

        let Some(row) = rows.next().await.map_err(libsql_error)? else {
            return Ok(0);
        };

        let value: String = row.get(0).map_err(libsql_error)?;
        value.parse::<i64>().map_err(|error| {
            StoreError::new(format!("invalid schema version in schema_meta: {error}"))
        })
    }

    async fn apply_migration(&self, version: i64) -> Result<(), StoreError> {
        match version {
            1 => {
                self.connection
                    .execute_batch(
                        r#"
                        CREATE TABLE IF NOT EXISTS operations (
                            device_id TEXT NOT NULL,
                            sequence INTEGER NOT NULL,
                            payload TEXT NOT NULL,
                            PRIMARY KEY (device_id, sequence)
                        );

                        CREATE TABLE IF NOT EXISTS catalog_state (
                            singleton INTEGER PRIMARY KEY CHECK (singleton = 1),
                            payload TEXT NOT NULL
                        );
                        "#,
                    )
                    .await
                    .map_err(libsql_error)?;
            }
            2 => {
                self.connection
                    .execute_batch(
                        r#"
                        CREATE TABLE IF NOT EXISTS replication_state (
                            peer_node_id TEXT PRIMARY KEY,
                            payload TEXT NOT NULL
                        );
                        "#,
                    )
                    .await
                    .map_err(libsql_error)?;
            }
            3 => {
                self.connection
                    .execute_batch(
                        r#"
                        CREATE TABLE IF NOT EXISTS blob_cache (
                            blob_id TEXT PRIMARY KEY,
                            payload TEXT NOT NULL
                        );
                        "#,
                    )
                    .await
                    .map_err(libsql_error)?;
            }
            _ => {
                return Err(StoreError::new(format!(
                    "unknown migration version {version}"
                )));
            }
        }

        Ok(())
    }
}

impl CatalogStore for LibsqlStore {
    async fn read_state(&self) -> Result<CatalogState, StoreError> {
        let mut rows = self
            .connection
            .query("SELECT payload FROM catalog_state WHERE singleton = 1", ())
            .await
            .map_err(libsql_error)?;

        let Some(row) = rows.next().await.map_err(libsql_error)? else {
            return Ok(CatalogState::default());
        };

        let payload: String = row.get(0).map_err(libsql_error)?;
        serde_json::from_str(&payload).map_err(serde_error)
    }

    async fn all_operations(&self) -> Result<Vec<Operation>, StoreError> {
        let mut rows = self
            .connection
            .query(
                r#"
                SELECT payload
                FROM operations
                ORDER BY device_id ASC, sequence ASC
                "#,
                (),
            )
            .await
            .map_err(libsql_error)?;

        let mut operations = Vec::new();
        while let Some(row) = rows.next().await.map_err(libsql_error)? {
            let payload: String = row.get(0).map_err(libsql_error)?;
            operations.push(serde_json::from_str(&payload).map_err(serde_error)?);
        }

        Ok(operations)
    }

    async fn contains_op(&self, op_id: &OpId) -> Result<bool, StoreError> {
        let mut rows = self
            .connection
            .query(
                r#"
                SELECT 1
                FROM operations
                WHERE device_id = ?1 AND sequence = ?2
                LIMIT 1
                "#,
                params![op_id.device_id.0.as_str(), op_id.sequence as i64],
            )
            .await
            .map_err(libsql_error)?;

        Ok(rows.next().await.map_err(libsql_error)?.is_some())
    }

    async fn persist_applied(
        &self,
        operation: &Operation,
        state: &CatalogState,
    ) -> Result<PersistOutcome, StoreError> {
        let payload = serde_json::to_string(operation).map_err(serde_error)?;
        let state_payload = serde_json::to_string(state).map_err(serde_error)?;

        let tx = self.connection.transaction().await.map_err(libsql_error)?;
        let mut rows = tx
            .query(
                r#"
                SELECT 1
                FROM operations
                WHERE device_id = ?1 AND sequence = ?2
                LIMIT 1
                "#,
                params![
                    operation.id.device_id.0.as_str(),
                    operation.id.sequence as i64
                ],
            )
            .await
            .map_err(libsql_error)?;

        if rows.next().await.map_err(libsql_error)?.is_some() {
            tx.rollback().await.map_err(libsql_error)?;
            return Ok(PersistOutcome::Duplicate);
        }

        tx.execute(
            r#"
            INSERT INTO operations (device_id, sequence, payload)
            VALUES (?1, ?2, ?3)
            "#,
            params![
                operation.id.device_id.0.as_str(),
                operation.id.sequence as i64,
                payload
            ],
        )
        .await
        .map_err(libsql_error)?;

        tx.execute(
            r#"
            INSERT INTO catalog_state (singleton, payload)
            VALUES (1, ?1)
            ON CONFLICT(singleton) DO UPDATE SET payload = excluded.payload
            "#,
            params![state_payload],
        )
        .await
        .map_err(libsql_error)?;

        tx.commit().await.map_err(libsql_error)?;
        Ok(PersistOutcome::Applied)
    }

    async fn rebuild_state_from_journal(&self) -> Result<CatalogState, StoreError> {
        let operations = self.all_operations().await?;
        rebuild_catalog_state(&operations)
    }

    async fn read_replication_state(
        &self,
        peer_node_id: &NodeId,
    ) -> Result<Option<PeerReplicationState>, StoreError> {
        let mut rows = self
            .connection
            .query(
                "SELECT payload FROM replication_state WHERE peer_node_id = ?1 LIMIT 1",
                params![peer_node_id.0.as_str()],
            )
            .await
            .map_err(libsql_error)?;

        let Some(row) = rows.next().await.map_err(libsql_error)? else {
            return Ok(None);
        };

        let payload: String = row.get(0).map_err(libsql_error)?;
        serde_json::from_str(&payload)
            .map(Some)
            .map_err(serde_error)
    }

    async fn list_replication_states(&self) -> Result<Vec<PeerReplicationState>, StoreError> {
        let mut rows = self
            .connection
            .query(
                "SELECT payload FROM replication_state ORDER BY peer_node_id ASC",
                (),
            )
            .await
            .map_err(libsql_error)?;

        let mut states = Vec::new();
        while let Some(row) = rows.next().await.map_err(libsql_error)? {
            let payload: String = row.get(0).map_err(libsql_error)?;
            states.push(serde_json::from_str(&payload).map_err(serde_error)?);
        }

        Ok(states)
    }

    async fn write_replication_state(
        &self,
        state: &PeerReplicationState,
    ) -> Result<(), StoreError> {
        let payload = serde_json::to_string(state).map_err(serde_error)?;
        self.connection
            .execute(
                r#"
                INSERT INTO replication_state (peer_node_id, payload)
                VALUES (?1, ?2)
                ON CONFLICT(peer_node_id) DO UPDATE SET payload = excluded.payload
                "#,
                params![state.peer_node_id.0.as_str(), payload],
            )
            .await
            .map_err(libsql_error)?;
        Ok(())
    }
}

impl BlobStore for LibsqlStore {
    async fn read_blob_entry(
        &self,
        blob_id: &BlobId,
    ) -> Result<Option<BlobCacheEntry>, StoreError> {
        let mut rows = self
            .connection
            .query(
                "SELECT payload FROM blob_cache WHERE blob_id = ?1 LIMIT 1",
                params![blob_id.0.as_str()],
            )
            .await
            .map_err(libsql_error)?;

        let Some(row) = rows.next().await.map_err(libsql_error)? else {
            return Ok(None);
        };

        let payload: String = row.get(0).map_err(libsql_error)?;
        serde_json::from_str(&payload)
            .map(Some)
            .map_err(serde_error)
    }

    async fn upsert_blob_entry(&self, entry: &BlobCacheEntry) -> Result<(), StoreError> {
        let payload = serde_json::to_string(entry).map_err(serde_error)?;
        self.connection
            .execute(
                r#"
                INSERT INTO blob_cache (blob_id, payload)
                VALUES (?1, ?2)
                ON CONFLICT(blob_id) DO UPDATE SET payload = excluded.payload
                "#,
                params![entry.blob_id.0.as_str(), payload],
            )
            .await
            .map_err(libsql_error)?;
        Ok(())
    }
}

fn rebuild_catalog_state(operations: &[Operation]) -> Result<CatalogState, StoreError> {
    let mut pending = operations.to_vec();
    let mut state = CatalogState::default();

    while !pending.is_empty() {
        let mut progressed = false;
        let mut remaining = Vec::with_capacity(pending.len());

        for operation in pending {
            if !state.clock.dominates(&operation.basis) && !state.clock.contains(&operation.id) {
                remaining.push(operation);
                continue;
            }

            match state.apply(&operation) {
                Ok(_) => progressed = true,
                Err(CatalogError::MissingDependencies { .. }) => remaining.push(operation),
                Err(error) => return Err(core_error(error)),
            }
        }

        if !progressed {
            return Err(StoreError::new(
                "could not rebuild catalog state from journal: unresolved causal gap",
            ));
        }

        pending = remaining;
    }

    Ok(state)
}

fn create_parent_dir(path: &Path) -> Result<(), StoreError> {
    if path == Path::new(":memory:") {
        return Ok(());
    }

    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|error| {
            StoreError::new(format!("failed to create store directory: {error}"))
        })?;
    }

    Ok(())
}

fn core_error(error: CatalogError) -> StoreError {
    StoreError::new(format!("catalog error: {error:?}"))
}

fn libsql_error(error: libsql::Error) -> StoreError {
    StoreError::new(format!("libsql error: {error}"))
}

fn serde_error(error: serde_json::Error) -> StoreError {
    StoreError::new(format!("serde error: {error}"))
}

#[cfg(test)]
mod tests {
    use tempfile::tempdir;

    use super::*;
    use tape_core::{
        CatalogSnapshot, DeviceId, OperationKind, Tag, TagId, TrackId, TrackRegistration,
        TrackSource,
    };

    fn register_track() -> Operation {
        Operation {
            id: OpId::new(DeviceId::from("desktop"), 1),
            basis: VersionVector::default(),
            kind: OperationKind::RegisterTrack {
                track: TrackRegistration::minimal(
                    "track-1",
                    "blob-1",
                    "Track",
                    "artist-1",
                    "Artist 1",
                    TrackSource::Missing,
                ),
            },
        }
    }

    fn register_tag(register_track: &Operation) -> Operation {
        Operation {
            id: OpId::new(DeviceId::from("desktop"), 2),
            basis: {
                let mut vv = VersionVector::default();
                vv.observe(&register_track.id);
                vv
            },
            kind: OperationKind::RegisterTag {
                tag: Tag {
                    id: TagId::from("tag-favorite"),
                    name: "favorite".to_owned(),
                },
            },
        }
    }

    fn add_tag(register_track: &Operation, register_tag: &Operation) -> Operation {
        Operation {
            id: OpId::new(DeviceId::from("phone"), 1),
            basis: {
                let mut vv = VersionVector::default();
                vv.observe(&register_track.id);
                vv.observe(&register_tag.id);
                vv
            },
            kind: OperationKind::AddTagToTrack {
                track_id: TrackId::from("track-1"),
                tag_id: TagId::from("tag-favorite"),
            },
        }
    }

    #[tokio::test]
    async fn in_memory_store_persists_state_and_rebuilds_from_journal() {
        let store = InMemoryStore::default();
        let register_track = register_track();
        let register_tag = register_tag(&register_track);

        let mut state = CatalogState::default();
        state.apply(&register_track).unwrap();
        state.apply(&register_tag).unwrap();

        assert_eq!(
            store
                .persist_applied(&register_track, &{
                    let mut partial = CatalogState::default();
                    partial.apply(&register_track).unwrap();
                    partial
                })
                .await
                .unwrap(),
            PersistOutcome::Applied
        );
        assert_eq!(
            store.persist_applied(&register_tag, &state).await.unwrap(),
            PersistOutcome::Applied
        );

        let stored = store.read_state().await.unwrap();
        let rebuilt = store.rebuild_state_from_journal().await.unwrap();
        let snapshot: CatalogSnapshot = stored.snapshot();

        assert_eq!(snapshot.tracks.len(), 1);
        assert_eq!(stored, rebuilt);
    }

    #[tokio::test]
    async fn in_memory_store_round_trips_replication_and_blob_state() {
        let store = InMemoryStore::default();
        let peer = PeerReplicationState {
            peer_node_id: NodeId::from("node-phone"),
            last_known_remote_clock: VersionVector {
                by_device: BTreeMap::from([(DeviceId::from("phone"), 4)]),
            },
            last_sent_clock: VersionVector {
                by_device: BTreeMap::from([(DeviceId::from("desktop"), 3)]),
            },
            last_sync_started_at_unix_ms: Some(100),
            last_sync_finished_at_unix_ms: Some(150),
            last_error: None,
        };
        store.write_replication_state(&peer).await.unwrap();

        let blob = BlobCacheEntry {
            blob_id: BlobId::from("blob-1"),
            status: BlobCacheStatus::Downloading,
            local_path: Some(PathBuf::from("/tmp/blob-1.part")),
            size_bytes: Some(2048),
        };
        store.upsert_blob_entry(&blob).await.unwrap();

        assert_eq!(
            store
                .read_replication_state(&NodeId::from("node-phone"))
                .await
                .unwrap(),
            Some(peer)
        );
        assert_eq!(
            store
                .read_blob_entry(&BlobId::from("blob-1"))
                .await
                .unwrap(),
            Some(blob)
        );
        assert!(!store.has_blob(&BlobId::from("blob-1")).await.unwrap());
    }

    #[tokio::test]
    async fn libsql_store_round_trips_state_replication_and_blob_cache() {
        let directory = tempdir().unwrap();
        let database_path = directory.path().join("catalog.db");
        let store = LibsqlStore::open(LibsqlStoreConfig::Local {
            path: database_path,
        })
        .await
        .unwrap();

        let register_track = register_track();
        let register_tag = register_tag(&register_track);
        let add_tag = add_tag(&register_track, &register_tag);

        let mut state = CatalogState::default();
        state.apply(&register_track).unwrap();
        store
            .persist_applied(&register_track, &state)
            .await
            .unwrap();
        state.apply(&register_tag).unwrap();
        store.persist_applied(&register_tag, &state).await.unwrap();
        state.apply(&add_tag).unwrap();
        store.persist_applied(&add_tag, &state).await.unwrap();

        let peer = PeerReplicationState {
            peer_node_id: NodeId::from("node-laptop"),
            last_known_remote_clock: state.clock.clone(),
            last_sent_clock: state.clock.clone(),
            last_sync_started_at_unix_ms: Some(10),
            last_sync_finished_at_unix_ms: Some(20),
            last_error: Some("none".to_owned()),
        };
        store.write_replication_state(&peer).await.unwrap();

        let blob = BlobCacheEntry {
            blob_id: BlobId::from("blob-1"),
            status: BlobCacheStatus::Present,
            local_path: Some(PathBuf::from("/music/cache/blob-1.flac")),
            size_bytes: Some(4096),
        };
        store.upsert_blob_entry(&blob).await.unwrap();

        let persisted_state = store.read_state().await.unwrap();
        let rebuilt_state = store.rebuild_state_from_journal().await.unwrap();
        assert_eq!(persisted_state, rebuilt_state);
        assert_eq!(persisted_state.snapshot().tags.len(), 1);
        assert_eq!(store.all_operations().await.unwrap().len(), 3);
        assert_eq!(
            store
                .read_replication_state(&NodeId::from("node-laptop"))
                .await
                .unwrap(),
            Some(peer)
        );
        assert_eq!(
            store
                .read_blob_entry(&BlobId::from("blob-1"))
                .await
                .unwrap(),
            Some(blob)
        );
        assert!(store.has_blob(&BlobId::from("blob-1")).await.unwrap());
    }

    #[tokio::test]
    async fn libsql_store_rebuilds_from_out_of_order_journal() {
        let directory = tempdir().unwrap();
        let database_path = directory.path().join("catalog.db");
        let store = LibsqlStore::open(LibsqlStoreConfig::Local {
            path: database_path.clone(),
        })
        .await
        .unwrap();

        let register_track = Operation {
            id: OpId::new(DeviceId::from("zzz-source"), 1),
            basis: VersionVector::default(),
            kind: OperationKind::RegisterTrack {
                track: TrackRegistration::minimal(
                    "track-1",
                    "blob-1",
                    "Track",
                    "artist-1",
                    "Artist 1",
                    TrackSource::Missing,
                ),
            },
        };
        let register_tag = Operation {
            id: OpId::new(DeviceId::from("zzz-source"), 2),
            basis: {
                let mut vv = VersionVector::default();
                vv.observe(&register_track.id);
                vv
            },
            kind: OperationKind::RegisterTag {
                tag: Tag {
                    id: TagId::from("tag-favorite"),
                    name: "favorite".to_owned(),
                },
            },
        };
        let add_tag = Operation {
            id: OpId::new(DeviceId::from("aaa-dependent"), 1),
            basis: {
                let mut vv = VersionVector::default();
                vv.observe(&register_track.id);
                vv.observe(&register_tag.id);
                vv
            },
            kind: OperationKind::AddTagToTrack {
                track_id: TrackId::from("track-1"),
                tag_id: TagId::from("tag-favorite"),
            },
        };

        let db = Builder::new_local(database_path).build().await.unwrap();
        let conn = db.connect().unwrap();
        conn.execute(
            "INSERT INTO operations (device_id, sequence, payload) VALUES (?1, ?2, ?3)",
            params![
                add_tag.id.device_id.0.as_str(),
                add_tag.id.sequence as i64,
                serde_json::to_string(&add_tag).unwrap()
            ],
        )
        .await
        .unwrap();
        conn.execute(
            "INSERT INTO operations (device_id, sequence, payload) VALUES (?1, ?2, ?3)",
            params![
                register_tag.id.device_id.0.as_str(),
                register_tag.id.sequence as i64,
                serde_json::to_string(&register_tag).unwrap()
            ],
        )
        .await
        .unwrap();
        conn.execute(
            "INSERT INTO operations (device_id, sequence, payload) VALUES (?1, ?2, ?3)",
            params![
                register_track.id.device_id.0.as_str(),
                register_track.id.sequence as i64,
                serde_json::to_string(&register_track).unwrap()
            ],
        )
        .await
        .unwrap();

        let rebuilt = store.rebuild_state_from_journal().await.unwrap();
        let snapshot = rebuilt.snapshot();
        assert_eq!(snapshot.tracks.len(), 1);
        assert_eq!(snapshot.tracks[0].tags, vec![TagId::from("tag-favorite")]);
    }

    #[tokio::test]
    async fn libsql_store_applies_pending_migrations() {
        let directory = tempdir().unwrap();
        let database_path = directory.path().join("catalog.db");

        let db = Builder::new_local(&database_path).build().await.unwrap();
        let conn = db.connect().unwrap();
        conn.execute_batch(
            r#"
            CREATE TABLE IF NOT EXISTS schema_meta (
                key TEXT PRIMARY KEY,
                value TEXT NOT NULL
            );
            INSERT INTO schema_meta (key, value) VALUES ('schema_version', '1');

            CREATE TABLE IF NOT EXISTS operations (
                device_id TEXT NOT NULL,
                sequence INTEGER NOT NULL,
                payload TEXT NOT NULL,
                PRIMARY KEY (device_id, sequence)
            );

            CREATE TABLE IF NOT EXISTS catalog_state (
                singleton INTEGER PRIMARY KEY CHECK (singleton = 1),
                payload TEXT NOT NULL
            );
            "#,
        )
        .await
        .unwrap();

        let store = LibsqlStore::open(LibsqlStoreConfig::Local {
            path: database_path,
        })
        .await
        .unwrap();

        assert_eq!(
            store.schema_version().await.unwrap(),
            CURRENT_SCHEMA_VERSION
        );

        let peer = PeerReplicationState {
            peer_node_id: NodeId::from("node-phone"),
            last_known_remote_clock: VersionVector::default(),
            last_sent_clock: VersionVector::default(),
            last_sync_started_at_unix_ms: None,
            last_sync_finished_at_unix_ms: None,
            last_error: None,
        };
        store.write_replication_state(&peer).await.unwrap();
        assert!(
            store
                .read_replication_state(&NodeId::from("node-phone"))
                .await
                .unwrap()
                .is_some()
        );
    }
}

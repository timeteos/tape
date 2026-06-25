use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use libsql::params;
use tape_core::BlobId;

use super::{Library, LibraryInfo};
use crate::file_transfer::{
    FileTransferDataType, FileTransferEvent, FileTransferId, FileTransferPeer, FileTransferRequest,
    FileTransferRequests, FileTransferService, FileTransferSource, FileTransferState,
};
use crate::{AppError, AppResult, LibraryStorageService};

#[derive(Debug, Clone, PartialEq, Eq)]
#[allow(dead_code)]
pub struct CreateLibraryInput {
    pub name: String,
    pub db_path: Option<PathBuf>,
    pub files_path: Option<PathBuf>,
}

#[derive(Clone)]
#[allow(dead_code)]
pub(crate) struct ConfigStore {
    pub db_path: PathBuf,
    pub(crate) connection: Arc<libsql::Connection>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct BlobTransferInput {
    pub blob_id: BlobId,
    pub size_bytes: u64,
}

#[allow(dead_code)]
impl ConfigStore {
    pub(crate) async fn open(db_path: PathBuf) -> AppResult<Self> {
        create_parent_dir(&db_path)?;
        let db_existed = db_path.exists();
        if !db_existed {
            eprintln!(
                "[tape-app] config store database does not exist, creating {}",
                db_path.display()
            );
        }

        let database = libsql::Builder::new_local(db_path.clone()).build().await?;
        let connection = database.connect()?;
        initialize_config_store(&connection).await?;

        if !db_existed {
            eprintln!(
                "[tape-app] config store database created {}",
                db_path.display()
            );
        }

        Ok(Self {
            db_path,
            connection: Arc::new(connection),
        })
    }

    pub async fn libraries(&self) -> AppResult<Vec<LibraryInfo>> {
        let mut rows = self
            .connection
            .query(
                r#"
                SELECT id, name, db_path, created_at_ms, last_synced_ms
                FROM libraries
                ORDER BY created_at_ms ASC, id ASC
                "#,
                (),
            )
            .await?;

        let mut libraries = Vec::new();
        while let Some(row) = rows.next().await? {
            libraries.push(library_info_from_row(row)?);
        }
        Ok(libraries)
    }

    pub async fn active_library(&self) -> AppResult<Option<LibraryInfo>> {
        let mut rows = self
            .connection
            .query(
                r#"
                SELECT libraries.id, libraries.name, libraries.db_path, libraries.created_at_ms, libraries.last_synced_ms
                FROM libraries
                JOIN config_store_meta ON config_store_meta.key = 'active_library_id'
                    AND config_store_meta.value = CAST(libraries.id AS TEXT)
                LIMIT 1
                "#,
                (),
            )
            .await?;

        if let Some(row) = rows.next().await? {
            return Ok(Some(library_info_from_row(row)?));
        }

        let libraries = self.libraries().await?;
        if libraries.len() == 1 {
            let library = libraries[0].clone();
            eprintln!(
                "[tape-app] config store has one library and no active library; selecting library_id={}",
                library.id
            );
            self.set_active_library(library.id).await?;
            return Ok(Some(library));
        }

        if !libraries.is_empty() {
            eprintln!(
                "[tape-app] config store has {} libraries but no active library",
                libraries.len()
            );
        }

        Ok(None)
    }

    pub async fn load_db(
        &self,
        input: LibraryInfo,
        device_id: impl Into<String>,
        device_name: impl Into<String>,
        storage: Arc<dyn LibraryStorageService>,
    ) -> AppResult<Library> {
        Library::open(input, device_id, device_name, storage).await
    }

    pub(crate) fn default_library_db_path(&self) -> PathBuf {
        self.db_path
            .parent()
            .map(|parent| parent.join("libraries").join("default").join("catalog.db"))
            .unwrap_or_else(|| PathBuf::from("libraries/default/catalog.db"))
    }

    pub(crate) async fn enqueue_database_transfer(
        &self,
        file_transfer: &dyn FileTransferService,
        peer: FileTransferPeer,
        size_bytes: u64,
    ) -> AppResult<FileTransferId> {
        self.enqueue_file_transfer(
            file_transfer,
            peer,
            FileTransferDataType::Database,
            vec![FileTransferRequest {
                source: FileTransferSource::Database,
                size_bytes,
                output_path: self.default_library_db_path(),
            }],
        )
        .await
    }

    pub(crate) async fn enqueue_blob_transfer(
        &self,
        file_transfer: &dyn FileTransferService,
        storage: &dyn LibraryStorageService,
        peer: FileTransferPeer,
        data_type: FileTransferDataType,
        blobs: Vec<BlobTransferInput>,
    ) -> AppResult<FileTransferId> {
        if !matches!(
            data_type,
            FileTransferDataType::Audio | FileTransferDataType::Artwork
        ) {
            return Err(AppError::new(
                "blob transfers must target audio or artwork storage",
            ));
        }

        storage.ensure_roots().await?;
        let file_requests = blobs
            .into_iter()
            .map(|blob| {
                let output_path = match data_type {
                    FileTransferDataType::Audio => storage.audio_path(&blob.blob_id, None),
                    FileTransferDataType::Artwork => {
                        storage.artwork_original_path(&blob.blob_id, None)
                    }
                    FileTransferDataType::Database => unreachable!(),
                };
                FileTransferRequest {
                    source: FileTransferSource::Blob(blob.blob_id),
                    size_bytes: blob.size_bytes,
                    output_path,
                }
            })
            .collect::<Vec<_>>();
        self.enqueue_file_transfer(file_transfer, peer, data_type, file_requests)
            .await
    }

    pub(crate) async fn file_transfer_requests(
        &self,
        transfer_id: &FileTransferId,
    ) -> AppResult<FileTransferRequests> {
        let mut rows = self
            .connection
            .query(
                r#"
                SELECT peer_id, peer_address, data_type, total_size_bytes
                FROM file_transfers
                WHERE id = ?1
                LIMIT 1
                "#,
                params![transfer_id.0.as_str()],
            )
            .await?;
        let row = rows.next().await?.ok_or_else(|| {
            AppError::new(format!("file transfer {} does not exist", transfer_id.0))
        })?;
        let peer = FileTransferPeer {
            peer_id: tape_core::PeerId(row.get(0)?),
            address: row.get(1)?,
        };
        let data_type = transfer_data_type_from_text(row.get::<String>(2)?.as_str())?;
        let total_size_bytes = u64_from_i64(row.get(3)?)?;

        let mut rows = self
            .connection
            .query(
                r#"
                SELECT source_kind, blob_id, expected_size_bytes, output_path
                FROM file_transfer_items
                WHERE transfer_id = ?1
                ORDER BY position ASC
                "#,
                params![transfer_id.0.as_str()],
            )
            .await?;
        let mut file_requests = Vec::new();
        while let Some(row) = rows.next().await? {
            let source_kind: String = row.get(0)?;
            let source = match source_kind.as_str() {
                "database" => FileTransferSource::Database,
                "blob" => FileTransferSource::Blob(BlobId(row.get(1)?)),
                other => {
                    return Err(AppError::new(format!(
                        "unknown file transfer source kind {other}"
                    )));
                }
            };
            file_requests.push(FileTransferRequest {
                source,
                size_bytes: u64_from_i64(row.get(2)?)?,
                output_path: PathBuf::from(row.get::<String>(3)?),
            });
        }

        Ok(FileTransferRequests {
            transfer_id: transfer_id.clone(),
            peer,
            data_type,
            total_size_bytes,
            file_requests,
        })
    }

    pub(crate) async fn update_file_transfer(&self, event: &FileTransferEvent) -> AppResult<()> {
        let (state, received_bytes, total_bytes) = transfer_state_values(event.state);
        self.connection
            .execute(
                r#"
                UPDATE file_transfers
                SET state = ?2,
                    received_bytes = COALESCE(?3, received_bytes),
                    total_size_bytes = COALESCE(?4, total_size_bytes),
                    last_error = ?5,
                    updated_at_ms = ?6
                WHERE id = ?1
                "#,
                params![
                    event.transfer_id.0.as_str(),
                    state,
                    received_bytes,
                    total_bytes,
                    event.last_error.as_deref(),
                    system_time_to_ms(SystemTime::now())?
                ],
            )
            .await?;
        Ok(())
    }

    pub(crate) async fn reconcile_file_transfers(
        &self,
        file_transfer: &dyn FileTransferService,
    ) -> AppResult<()> {
        file_transfer.reconcile().await?;
        for transfer_id in self.active_file_transfer_ids().await? {
            match file_transfer.subscribe(&transfer_id).await {
                Ok(_) => {}
                Err(_) => {
                    // In-process platforms lose worker state when the app exits; the persisted
                    // request is enough to recreate it. Native background services normally
                    // return an existing watch and skip this branch.
                    let requests = self.file_transfer_requests(&transfer_id).await?;
                    file_transfer.enqueue(requests).await?;
                }
            }
        }
        Ok(())
    }

    pub async fn create(&self, input: CreateLibraryInput) -> AppResult<LibraryInfo> {
        let Some(db_path) = input.db_path else {
            return Err(AppError::new("library database path is required"));
        };
        self.add_existing_library(input.name, db_path).await
    }

    pub(crate) async fn add_existing_library(
        &self,
        name: String,
        db_path: PathBuf,
    ) -> AppResult<LibraryInfo> {
        let name = name.trim().to_owned();
        if name.is_empty() {
            return Err(AppError::new("library name is required"));
        }

        if let Some(parent) = db_path.parent() {
            std::fs::create_dir_all(parent).map_err(|error| {
                AppError::new(format!(
                    "failed to create library directory {}: {error}",
                    parent.display()
                ))
            })?;
        }

        let now = system_time_to_ms(SystemTime::now())?;
        let db_path_text = db_path.to_string_lossy().to_string();
        eprintln!(
            "[tape-app] adding library record name={} db={}",
            name,
            db_path.display()
        );
        self.connection
            .execute(
                r#"
                INSERT INTO libraries (name, db_path, created_at_ms, last_synced_ms)
                VALUES (?1, ?2, ?3, NULL)
                ON CONFLICT(db_path) DO UPDATE SET name = excluded.name
                "#,
                params![name.as_str(), db_path_text.as_str(), now],
            )
            .await?;

        let library = self
            .library_by_db_path(&db_path_text)
            .await?
            .ok_or_else(|| AppError::new("created library record could not be loaded"))?;
        self.set_active_library(library.id).await?;
        Ok(library)
    }

    pub fn replicate(&self, _origin: LibraryInfo, _user_entered_code: String) -> Library {
        todo!()
    }

    pub fn delete_library(&self, _lib_id: i64) -> bool {
        todo!()
    }

    // User settings and app-state persistence belong here too.

    async fn set_active_library(&self, library_id: u64) -> AppResult<()> {
        self.connection
            .execute(
                r#"
                INSERT INTO config_store_meta (key, value)
                VALUES ('active_library_id', ?1)
                ON CONFLICT(key) DO UPDATE SET value = excluded.value
                "#,
                params![library_id.to_string()],
            )
            .await?;
        Ok(())
    }

    async fn library_by_db_path(&self, db_path: &str) -> AppResult<Option<LibraryInfo>> {
        let mut rows = self
            .connection
            .query(
                r#"
                SELECT id, name, db_path, created_at_ms, last_synced_ms
                FROM libraries
                WHERE db_path = ?1
                LIMIT 1
                "#,
                params![db_path],
            )
            .await?;

        rows.next().await?.map(library_info_from_row).transpose()
    }

    async fn enqueue_file_transfer(
        &self,
        file_transfer: &dyn FileTransferService,
        peer: FileTransferPeer,
        data_type: FileTransferDataType,
        file_requests: Vec<FileTransferRequest>,
    ) -> AppResult<FileTransferId> {
        let total_size_bytes = file_requests.iter().try_fold(0_u64, |total, request| {
            total
                .checked_add(request.size_bytes)
                .ok_or_else(|| AppError::new("file transfer total size exceeds supported limits"))
        })?;
        let requests = FileTransferRequests {
            transfer_id: FileTransferId::new(),
            peer,
            data_type,
            total_size_bytes,
            file_requests,
        };
        self.persist_file_transfer(&requests).await?;
        if let Err(error) = file_transfer.enqueue(requests.clone()).await {
            self.mark_file_transfer_failed(&requests.transfer_id, &error.message)
                .await?;
            return Err(error);
        }
        Ok(requests.transfer_id)
    }

    async fn persist_file_transfer(&self, requests: &FileTransferRequests) -> AppResult<()> {
        let now = system_time_to_ms(SystemTime::now())?;
        let transaction = self.connection.transaction().await?;
        transaction
            .execute(
                r#"
                INSERT INTO file_transfers (
                    id, peer_id, peer_address, data_type, state, received_bytes,
                    total_size_bytes, last_error, created_at_ms, updated_at_ms
                )
                VALUES (?1, ?2, ?3, ?4, 'pending', 0, ?5, NULL, ?6, ?6)
                "#,
                params![
                    requests.transfer_id.0.as_str(),
                    requests.peer.peer_id.0.as_str(),
                    requests.peer.address.as_str(),
                    transfer_data_type_text(requests.data_type),
                    i64_from_u64(requests.total_size_bytes)?,
                    now
                ],
            )
            .await?;

        for (position, request) in requests.file_requests.iter().enumerate() {
            let (source_kind, blob_id) = match &request.source {
                FileTransferSource::Database => ("database", None),
                FileTransferSource::Blob(blob_id) => ("blob", Some(blob_id.0.as_str())),
            };
            transaction
                .execute(
                    r#"
                    INSERT INTO file_transfer_items (
                        transfer_id, position, source_kind, blob_id,
                        expected_size_bytes, output_path
                    )
                    VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                    "#,
                    params![
                        requests.transfer_id.0.as_str(),
                        i64::try_from(position)
                            .map_err(|_| AppError::new("too many file transfer items"))?,
                        source_kind,
                        blob_id,
                        i64_from_u64(request.size_bytes)?,
                        request.output_path.to_string_lossy().as_ref()
                    ],
                )
                .await?;
        }
        transaction.commit().await?;
        Ok(())
    }

    pub(crate) async fn active_file_transfer_ids(&self) -> AppResult<Vec<FileTransferId>> {
        let mut rows = self
            .connection
            .query(
                r#"
                SELECT id
                FROM file_transfers
                WHERE state IN ('pending', 'running', 'waiting_for_connection')
                ORDER BY created_at_ms ASC
                "#,
                (),
            )
            .await?;
        let mut ids = Vec::new();
        while let Some(row) = rows.next().await? {
            ids.push(FileTransferId(row.get(0)?));
        }
        Ok(ids)
    }

    async fn mark_file_transfer_failed(
        &self,
        transfer_id: &FileTransferId,
        message: &str,
    ) -> AppResult<()> {
        self.connection
            .execute(
                r#"
                UPDATE file_transfers
                SET state = 'failed', last_error = ?2, updated_at_ms = ?3
                WHERE id = ?1
                "#,
                params![
                    transfer_id.0.as_str(),
                    message,
                    system_time_to_ms(SystemTime::now())?
                ],
            )
            .await?;
        Ok(())
    }
}

fn create_parent_dir(path: &Path) -> AppResult<()> {
    if path == Path::new(":memory:") {
        return Ok(());
    }

    let Some(parent) = path.parent() else {
        return Ok(());
    };

    if !parent.exists() {
        eprintln!(
            "[tape-app] config store directory does not exist, creating {}",
            parent.display()
        );
    }

    std::fs::create_dir_all(parent).map_err(|error| {
        AppError::new(format!(
            "failed to create config store directory {}: {error}",
            parent.display()
        ))
    })
}

async fn initialize_config_store(connection: &libsql::Connection) -> AppResult<()> {
    connection
        .execute(
            r#"
            CREATE TABLE IF NOT EXISTS config_store_meta (
                key TEXT PRIMARY KEY,
                value TEXT NOT NULL
            )
            "#,
            (),
        )
        .await?;
    connection
        .execute_batch(
            r#"
            CREATE TABLE IF NOT EXISTS file_transfers (
                id TEXT PRIMARY KEY,
                peer_id TEXT NOT NULL,
                peer_address TEXT NOT NULL,
                data_type TEXT NOT NULL,
                state TEXT NOT NULL,
                received_bytes INTEGER NOT NULL DEFAULT 0,
                total_size_bytes INTEGER NOT NULL,
                last_error TEXT,
                created_at_ms INTEGER NOT NULL,
                updated_at_ms INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS file_transfer_items (
                transfer_id TEXT NOT NULL,
                position INTEGER NOT NULL,
                source_kind TEXT NOT NULL,
                blob_id TEXT,
                expected_size_bytes INTEGER NOT NULL,
                output_path TEXT NOT NULL,
                PRIMARY KEY (transfer_id, position),
                FOREIGN KEY (transfer_id) REFERENCES file_transfers(id) ON DELETE CASCADE
            );

            CREATE INDEX IF NOT EXISTS file_transfers_state_idx
                ON file_transfers(state);
            "#,
        )
        .await?;
    connection
        .execute(
            r#"
            CREATE TABLE IF NOT EXISTS libraries (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                name TEXT NOT NULL,
                db_path TEXT NOT NULL UNIQUE,
                created_at_ms INTEGER NOT NULL,
                last_synced_ms INTEGER
            )
            "#,
            (),
        )
        .await?;
    connection
        .execute(
            r#"
            INSERT INTO config_store_meta (key, value)
            VALUES ('schema_version', '2')
            ON CONFLICT(key) DO UPDATE SET value = excluded.value
            "#,
            (),
        )
        .await?;
    Ok(())
}

fn transfer_data_type_text(data_type: FileTransferDataType) -> &'static str {
    match data_type {
        FileTransferDataType::Database => "database",
        FileTransferDataType::Audio => "audio",
        FileTransferDataType::Artwork => "artwork",
    }
}

fn transfer_data_type_from_text(value: &str) -> AppResult<FileTransferDataType> {
    match value {
        "database" => Ok(FileTransferDataType::Database),
        "audio" => Ok(FileTransferDataType::Audio),
        "artwork" => Ok(FileTransferDataType::Artwork),
        other => Err(AppError::new(format!(
            "unknown file transfer data type {other}"
        ))),
    }
}

fn transfer_state_values(state: FileTransferState) -> (&'static str, Option<i64>, Option<i64>) {
    match state {
        FileTransferState::Pending => ("pending", Some(0), None),
        FileTransferState::Running {
            received_bytes,
            total_bytes,
        } => (
            "running",
            Some(i64_from_u64_saturating(received_bytes)),
            Some(i64_from_u64_saturating(total_bytes)),
        ),
        FileTransferState::WaitingForConnection => ("waiting_for_connection", None, None),
        FileTransferState::Completed => ("completed", None, None),
        FileTransferState::Failed => ("failed", None, None),
        FileTransferState::Cancelled => ("cancelled", None, None),
    }
}

fn i64_from_u64(value: u64) -> AppResult<i64> {
    i64::try_from(value).map_err(|_| AppError::new("file transfer size exceeds database limits"))
}

fn u64_from_i64(value: i64) -> AppResult<u64> {
    u64::try_from(value).map_err(|_| AppError::new("file transfer size is negative"))
}

fn i64_from_u64_saturating(value: u64) -> i64 {
    i64::try_from(value).unwrap_or(i64::MAX)
}

fn library_info_from_row(row: libsql::Row) -> AppResult<LibraryInfo> {
    let id: i64 = row.get(0)?;
    let name = row.get(1)?;
    let db_path = PathBuf::from(row.get::<String>(2)?);
    let created_at_ms = row.get(3)?;
    let last_synced_ms = row.get::<Option<i64>>(4)?;

    Ok(LibraryInfo {
        id: u64::try_from(id).map_err(|_| AppError::new("library id is negative"))?,
        name,
        created_at: system_time_from_ms(created_at_ms)?,
        db_path,
        last_synced: last_synced_ms.map(system_time_from_ms).transpose()?,
    })
}

fn system_time_to_ms(time: SystemTime) -> AppResult<i64> {
    let duration = time
        .duration_since(UNIX_EPOCH)
        .map_err(|error| AppError::new(format!("system time is before the Unix epoch: {error}")))?;
    i64::try_from(duration.as_millis()).map_err(|_| AppError::new("timestamp is too large"))
}

fn system_time_from_ms(timestamp_ms: i64) -> AppResult<SystemTime> {
    let timestamp_ms =
        u64::try_from(timestamp_ms).map_err(|_| AppError::new("timestamp is negative"))?;
    Ok(UNIX_EPOCH + Duration::from_millis(timestamp_ms))
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::path::PathBuf;
    use std::sync::Mutex;

    use tape_core::{BlobId, PeerId};
    use tokio::sync::watch;

    use super::{BlobTransferInput, ConfigStore, CreateLibraryInput};
    use crate::{
        AppError, AppResult, ArtworkImageFormat, ArtworkThumbnailSpec, FileTransferDataType,
        FileTransferEvent, FileTransferFuture, FileTransferId, FileTransferPeer,
        FileTransferRequests, FileTransferService, FileTransferState, LibraryStorageFuture,
        LibraryStorageService, TransferWatch,
    };

    #[tokio::test]
    async fn open_creates_parent_directory_and_database_file() {
        let tempdir = tempfile::tempdir().unwrap();
        let db_path = tempdir.path().join("missing").join("config.db");

        let _store = ConfigStore::open(db_path.clone()).await.unwrap();

        assert!(db_path.parent().unwrap().exists());
        assert!(db_path.exists());
    }

    #[tokio::test]
    async fn create_library_sets_active_library() {
        let tempdir = tempfile::tempdir().unwrap();
        let store = ConfigStore::open(tempdir.path().join("config.db"))
            .await
            .unwrap();
        let library_db = tempdir
            .path()
            .join("libraries")
            .join("default")
            .join("catalog.db");

        let created = store
            .create(CreateLibraryInput {
                name: "Tape Library".to_owned(),
                db_path: Some(library_db.clone()),
                files_path: None,
            })
            .await
            .unwrap();

        assert_eq!(created.db_path, library_db);
        assert_eq!(store.libraries().await.unwrap(), vec![created.clone()]);
        assert_eq!(store.active_library().await.unwrap(), Some(created));
    }

    #[tokio::test]
    async fn blob_transfer_uses_platform_storage_path_and_persists_intent() {
        let tempdir = tempfile::tempdir().unwrap();
        let store = ConfigStore::open(tempdir.path().join("config.db"))
            .await
            .unwrap();
        let transfer = RecordingFileTransferService::default();
        let storage = TestStorage {
            root: tempdir.path().join("files"),
        };
        let blob_id = BlobId("blake3:abc".to_owned());

        let transfer_id = store
            .enqueue_blob_transfer(
                &transfer,
                &storage,
                FileTransferPeer {
                    peer_id: PeerId("peer:main".to_owned()),
                    address: "127.0.0.1:1234".to_owned(),
                },
                FileTransferDataType::Artwork,
                vec![BlobTransferInput {
                    blob_id: blob_id.clone(),
                    size_bytes: 42,
                }],
            )
            .await
            .unwrap();

        let expected_path = storage.artwork_original_path(&blob_id, None);
        let persisted = store.file_transfer_requests(&transfer_id).await.unwrap();
        assert_eq!(persisted.file_requests[0].output_path, expected_path);
        assert_eq!(persisted.total_size_bytes, 42);
        assert_eq!(transfer.requests.lock().unwrap()[0], persisted);

        let mut rows = store
            .connection
            .query(
                r#"
                SELECT file_transfers.id, file_transfer_items.output_path
                FROM file_transfers
                JOIN file_transfer_items
                    ON file_transfer_items.transfer_id = file_transfers.id
                "#,
                (),
            )
            .await
            .unwrap();
        let row = rows.next().await.unwrap().unwrap();
        assert_eq!(row.get::<String>(0).unwrap(), transfer_id.0);
        assert_eq!(PathBuf::from(row.get::<String>(1).unwrap()), expected_path);
    }

    #[derive(Default)]
    struct RecordingFileTransferService {
        requests: Mutex<Vec<FileTransferRequests>>,
        events: Mutex<BTreeMap<FileTransferId, watch::Sender<FileTransferEvent>>>,
    }

    impl FileTransferService for RecordingFileTransferService {
        fn subscribe<'a>(
            &'a self,
            transfer_id: &'a FileTransferId,
        ) -> FileTransferFuture<'a, AppResult<TransferWatch>> {
            Box::pin(async move {
                self.events
                    .lock()
                    .map_err(|_| AppError::new("test transfers unavailable"))?
                    .get(transfer_id)
                    .map(|events| events.subscribe())
                    .ok_or_else(|| AppError::new("test transfer not found"))
            })
        }

        fn enqueue<'a>(
            &'a self,
            request: FileTransferRequests,
        ) -> FileTransferFuture<'a, AppResult<()>> {
            Box::pin(async move {
                let id = request.transfer_id.clone();
                let (events, _) = watch::channel(FileTransferEvent {
                    state: FileTransferState::Pending,
                    transfer_id: id.clone(),
                    source: request
                        .file_requests
                        .first()
                        .map(|request| request.source.clone()),
                    last_error: None,
                });
                self.requests
                    .lock()
                    .map_err(|_| AppError::new("test requests unavailable"))?
                    .push(request);
                self.events
                    .lock()
                    .map_err(|_| AppError::new("test transfers unavailable"))?
                    .insert(id.clone(), events);
                Ok(())
            })
        }

        fn cancel<'a>(
            &'a self,
            _transfer_id: FileTransferId,
        ) -> FileTransferFuture<'a, AppResult<()>> {
            Box::pin(async move { Ok(()) })
        }

        fn reconcile<'a>(&'a self) -> FileTransferFuture<'a, AppResult<()>> {
            Box::pin(async move { Ok(()) })
        }
    }

    struct TestStorage {
        root: PathBuf,
    }

    impl LibraryStorageService for TestStorage {
        fn ensure_roots<'a>(&'a self) -> LibraryStorageFuture<'a, AppResult<()>> {
            Box::pin(async move {
                tokio::fs::create_dir_all(&self.root)
                    .await
                    .map_err(|error| AppError::new(format!("test storage error: {error}")))?;
                Ok(())
            })
        }

        fn artwork_thumbnail_specs(&self) -> Vec<ArtworkThumbnailSpec> {
            vec![ArtworkThumbnailSpec {
                edge_px: 64,
                format: ArtworkImageFormat::Jpeg,
            }]
        }

        fn audio_path(&self, blob_id: &BlobId, _file_extension: Option<&str>) -> PathBuf {
            self.root.join("audio").join(&blob_id.0)
        }

        fn audio_uri(&self, blob_id: &BlobId, file_extension: Option<&str>) -> String {
            self.audio_path(blob_id, file_extension)
                .display()
                .to_string()
        }

        fn artwork_original_path(
            &self,
            blob_id: &BlobId,
            _file_extension: Option<&str>,
        ) -> PathBuf {
            self.root.join("artwork").join(&blob_id.0)
        }

        fn artwork_original_uri(&self, blob_id: &BlobId, file_extension: Option<&str>) -> String {
            self.artwork_original_path(blob_id, file_extension)
                .display()
                .to_string()
        }

        fn artwork_thumbnail_path(&self, blob_id: &BlobId, spec: ArtworkThumbnailSpec) -> PathBuf {
            self.root
                .join("thumbs")
                .join(spec.edge_px.to_string())
                .join(&blob_id.0)
        }

        fn artwork_thumbnail_uri(&self, blob_id: &BlobId, spec: ArtworkThumbnailSpec) -> String {
            self.artwork_thumbnail_path(blob_id, spec)
                .display()
                .to_string()
        }
    }
}

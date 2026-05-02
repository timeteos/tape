use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::Arc;

use tape_catalog::Catalog;
use tape_core::TrackId;
use tape_playback::{PlaybackEvent, PlaybackSnapshot};
use tape_replication::{BlobDownloadSummary, PairedPeer, ReplicationManager};
use tokio::sync::broadcast;

use crate::AppError;

pub type AppFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;
pub type PlaybackEventStream = broadcast::Receiver<PlaybackEvent>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StorageFileMetadata {
    pub len: u64,
    pub readonly: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportReadyDatabase {
    pub incoming_path: PathBuf,
    pub import_path: PathBuf,
    pub metadata: Option<StorageFileMetadata>,
}

impl ImportReadyDatabase {
    pub fn describe(&self) -> String {
        let metadata = self
            .metadata
            .as_ref()
            .map(|metadata| format!("len={} readonly={}", metadata.len, metadata.readonly))
            .unwrap_or_else(|| "metadata=unavailable".to_owned());
        format!(
            "incoming={} import={} {metadata}",
            self.incoming_path.display(),
            self.import_path.display()
        )
    }
}

pub trait AppStorage: Send + Sync {
    fn catalog_db_path(&self) -> PathBuf;

    fn blob_root(&self) -> PathBuf;

    fn artwork_cache_dir(&self) -> PathBuf;

    fn incoming_database_download_path<'a>(&'a self) -> AppFuture<'a, Result<PathBuf, AppError>>;

    fn promote_incoming_database_for_import<'a>(
        &'a self,
        incoming_path: PathBuf,
    ) -> AppFuture<'a, Result<ImportReadyDatabase, AppError>>;

    fn cleanup_temporary_database_artifacts<'a>(
        &'a self,
        paths: Vec<PathBuf>,
    ) -> AppFuture<'a, Result<(), AppError>>;

    fn file_metadata<'a>(
        &'a self,
        path: PathBuf,
    ) -> AppFuture<'a, Result<StorageFileMetadata, AppError>>;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NativeAppStorage {
    catalog_db_path: PathBuf,
    blob_root: PathBuf,
    artwork_cache_dir: PathBuf,
    staging_root: PathBuf,
}

impl NativeAppStorage {
    pub fn new(
        catalog_db_path: impl Into<PathBuf>,
        blob_root: impl Into<PathBuf>,
        artwork_cache_dir: impl Into<PathBuf>,
    ) -> Self {
        let catalog_db_path = catalog_db_path.into();
        let staging_root = default_staging_root_for_db(&catalog_db_path);
        Self {
            catalog_db_path,
            blob_root: blob_root.into(),
            artwork_cache_dir: artwork_cache_dir.into(),
            staging_root,
        }
    }

    pub fn with_staging_root(mut self, staging_root: impl Into<PathBuf>) -> Self {
        self.staging_root = staging_root.into();
        self
    }

    fn incoming_database_path(&self) -> PathBuf {
        self.staging_root.join("catalog.incoming.db")
    }

    fn import_ready_database_path(&self) -> PathBuf {
        self.staging_root.join("catalog.import-ready.db")
    }
}

impl AppStorage for NativeAppStorage {
    fn catalog_db_path(&self) -> PathBuf {
        self.catalog_db_path.clone()
    }

    fn blob_root(&self) -> PathBuf {
        self.blob_root.clone()
    }

    fn artwork_cache_dir(&self) -> PathBuf {
        self.artwork_cache_dir.clone()
    }

    fn incoming_database_download_path<'a>(&'a self) -> AppFuture<'a, Result<PathBuf, AppError>> {
        Box::pin(async move {
            tokio::fs::create_dir_all(&self.staging_root)
                .await
                .map_err(|error| {
                    AppError::new(format!(
                        "failed to create database staging directory {}: {error}",
                        self.staging_root.display()
                    ))
                })?;
            let incoming_path = self.incoming_database_path();
            let import_path = self.import_ready_database_path();
            remove_file_if_exists(&incoming_path).await?;
            remove_file_if_exists(&import_path).await?;
            Ok(incoming_path)
        })
    }

    fn promote_incoming_database_for_import<'a>(
        &'a self,
        incoming_path: PathBuf,
    ) -> AppFuture<'a, Result<ImportReadyDatabase, AppError>> {
        Box::pin(async move {
            tokio::fs::create_dir_all(&self.staging_root)
                .await
                .map_err(|error| {
                    AppError::new(format!(
                        "failed to create database staging directory {}: {error}",
                        self.staging_root.display()
                    ))
                })?;
            let import_path = self.import_ready_database_path();
            remove_file_if_exists(&import_path).await?;
            tokio::fs::copy(&incoming_path, &import_path)
                .await
                .map_err(|error| {
                    AppError::new(format!(
                        "failed to promote downloaded database {} to import-ready path {}: {error}",
                        incoming_path.display(),
                        import_path.display()
                    ))
                })?;
            let metadata = self.file_metadata(import_path.clone()).await.ok();
            Ok(ImportReadyDatabase {
                incoming_path,
                import_path,
                metadata,
            })
        })
    }

    fn cleanup_temporary_database_artifacts<'a>(
        &'a self,
        paths: Vec<PathBuf>,
    ) -> AppFuture<'a, Result<(), AppError>> {
        Box::pin(async move {
            for path in paths {
                remove_file_if_exists(&path).await?;
            }
            Ok(())
        })
    }

    fn file_metadata<'a>(
        &'a self,
        path: PathBuf,
    ) -> AppFuture<'a, Result<StorageFileMetadata, AppError>> {
        Box::pin(async move {
            let metadata = tokio::fs::metadata(&path).await.map_err(|error| {
                AppError::new(format!(
                    "failed to read metadata for {}: {error}",
                    path.display()
                ))
            })?;
            Ok(StorageFileMetadata {
                len: metadata.len(),
                readonly: metadata.permissions().readonly(),
            })
        })
    }
}

fn default_staging_root_for_db(db_path: &Path) -> PathBuf {
    db_path
        .parent()
        .map(|parent| parent.join(".tape-staging"))
        .unwrap_or_else(|| PathBuf::from(".tape-staging"))
}

async fn remove_file_if_exists(path: &Path) -> Result<(), AppError> {
    match tokio::fs::remove_file(path).await {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(AppError::new(format!(
            "failed to remove temporary file {}: {error}",
            path.display()
        ))),
    }
}

pub trait PlaybackService: Send + Sync {
    fn play_track<'a>(
        &'a self,
        track_id: TrackId,
    ) -> AppFuture<'a, Result<PlaybackSnapshot, AppError>>;

    fn play<'a>(&'a self) -> AppFuture<'a, Result<PlaybackSnapshot, AppError>>;

    fn pause<'a>(&'a self) -> AppFuture<'a, Result<PlaybackSnapshot, AppError>>;

    fn seek<'a>(&'a self, position_ms: u64) -> AppFuture<'a, Result<PlaybackSnapshot, AppError>>;

    fn stop<'a>(&'a self) -> AppFuture<'a, Result<PlaybackSnapshot, AppError>>;

    fn skip<'a>(&'a self) -> AppFuture<'a, Result<PlaybackSnapshot, AppError>>;

    fn snapshot<'a>(&'a self) -> AppFuture<'a, Result<PlaybackSnapshot, AppError>>;

    fn subscribe(&self) -> PlaybackEventStream;
}

impl PlaybackService for tape_playback::PlaybackService<Catalog> {
    fn play_track<'a>(
        &'a self,
        track_id: TrackId,
    ) -> AppFuture<'a, Result<PlaybackSnapshot, AppError>> {
        Box::pin(async move {
            tape_playback::PlaybackService::play_track(self, track_id)
                .await
                .map_err(AppError::from)
        })
    }

    fn play<'a>(&'a self) -> AppFuture<'a, Result<PlaybackSnapshot, AppError>> {
        Box::pin(async move {
            tape_playback::PlaybackService::play(self)
                .await
                .map_err(AppError::from)
        })
    }

    fn pause<'a>(&'a self) -> AppFuture<'a, Result<PlaybackSnapshot, AppError>> {
        Box::pin(async move {
            tape_playback::PlaybackService::pause(self)
                .await
                .map_err(AppError::from)
        })
    }

    fn seek<'a>(&'a self, position_ms: u64) -> AppFuture<'a, Result<PlaybackSnapshot, AppError>> {
        Box::pin(async move {
            tape_playback::PlaybackService::seek(self, position_ms)
                .await
                .map_err(AppError::from)
        })
    }

    fn stop<'a>(&'a self) -> AppFuture<'a, Result<PlaybackSnapshot, AppError>> {
        Box::pin(async move {
            tape_playback::PlaybackService::stop(self)
                .await
                .map_err(AppError::from)
        })
    }

    fn skip<'a>(&'a self) -> AppFuture<'a, Result<PlaybackSnapshot, AppError>> {
        Box::pin(async move {
            tape_playback::PlaybackService::skip(self)
                .await
                .map_err(AppError::from)
        })
    }

    fn snapshot<'a>(&'a self) -> AppFuture<'a, Result<PlaybackSnapshot, AppError>> {
        Box::pin(async move {
            tape_playback::PlaybackService::snapshot(self)
                .await
                .map_err(AppError::from)
        })
    }

    fn subscribe(&self) -> PlaybackEventStream {
        self.subscribe_events()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlobDownloadRequest {
    pub peer: PairedPeer,
    pub track_ids: Vec<TrackId>,
}

pub trait BlobTransferService: Send + Sync {
    fn request_download<'a>(
        &'a self,
        request: BlobDownloadRequest,
    ) -> AppFuture<'a, Result<BlobDownloadSummary, AppError>>;

    fn cancel_download<'a>(&'a self, operation_id: String) -> AppFuture<'a, Result<(), AppError>>;
}

pub struct RustBlobTransferService {
    catalog: Arc<Catalog>,
    replication: Arc<ReplicationManager>,
    storage: Arc<dyn AppStorage>,
}

impl RustBlobTransferService {
    pub fn new(
        catalog: Arc<Catalog>,
        replication: Arc<ReplicationManager>,
        storage: Arc<dyn AppStorage>,
    ) -> Self {
        Self {
            catalog,
            replication,
            storage,
        }
    }
}

impl BlobTransferService for RustBlobTransferService {
    fn request_download<'a>(
        &'a self,
        request: BlobDownloadRequest,
    ) -> AppFuture<'a, Result<BlobDownloadSummary, AppError>> {
        Box::pin(async move {
            let blob_root = self.storage.blob_root();
            self.replication
                .download_tracks(&self.catalog, &request.peer, request.track_ids, &blob_root)
                .await
                .map_err(AppError::from)
        })
    }

    fn cancel_download<'a>(&'a self, operation_id: String) -> AppFuture<'a, Result<(), AppError>> {
        Box::pin(async move {
            Err(AppError::new(format!(
                "download operation {operation_id} cannot be cancelled by the Rust blob transfer service yet"
            )))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{AppStorage, NativeAppStorage};

    #[test]
    fn native_storage_stages_promotes_and_cleans_import_database() {
        let tempdir = tempfile::tempdir().unwrap();
        let storage = NativeAppStorage::new(
            tempdir.path().join("catalog.db"),
            tempdir.path().join("files"),
            tempdir.path().join("artwork"),
        )
        .with_staging_root(tempdir.path().join("staging"));
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();

        runtime.block_on(async {
            let incoming = storage.incoming_database_download_path().await.unwrap();
            std::fs::write(&incoming, b"database-bytes").unwrap();

            let import = storage
                .promote_incoming_database_for_import(incoming.clone())
                .await
                .unwrap();

            assert_eq!(import.incoming_path, incoming);
            assert_eq!(
                std::fs::read(&import.import_path).unwrap(),
                b"database-bytes"
            );
            assert_eq!(import.metadata.unwrap().len, 14);

            storage
                .cleanup_temporary_database_artifacts(vec![
                    import.incoming_path,
                    import.import_path.clone(),
                ])
                .await
                .unwrap();

            assert!(!incoming.exists());
            assert!(!import.import_path.exists());
        });
    }
}

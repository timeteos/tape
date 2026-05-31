use std::path::{Path, PathBuf};
use std::sync::Arc;

use base64::Engine;
use tape_catalog::{BlobCacheEntry, BlobCacheStatus};
use tape_core::{BlobId, PeerId};
use tape_replication::{FetchBlob, PairedPeer, ReplicationTransport, TcpJsonTransport};
use tokio::sync::broadcast;

use crate::file_transfer::{
    FileTransferKind, FileTransferPayload, FileTransferPeer, FileTransferRequest,
    FileTransferService, FileTransferState,
};
use crate::library_storage::{ArtworkImageFormat, LibraryStorageService};
use crate::managers::Library;
use crate::{AppError, AppResult, ProgressViewModel};

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct DownloadJobId(pub String);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DownloadJobState {
    Pending,
    Running,
    WaitingForConnection,
    Completed(Vec<DownloadedBlob>),
    Failed(String),
    Cancelled,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DownloadedBlob {
    pub blob_id: BlobId,
    pub path: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DownloadJobSnapshot {
    pub id: DownloadJobId,
    pub state: DownloadJobState,
    pub blobs: Vec<BlobId>,
    pub progress: Option<ProgressViewModel>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DownloadEvent {
    JobChanged(DownloadJobSnapshot),
    Progress {
        id: DownloadJobId,
        progress: ProgressViewModel,
    },
}

#[derive(Clone)]
#[allow(dead_code)]
pub struct DownloadManager {
    file_transfer: Arc<dyn FileTransferService>,
    storage: Arc<dyn LibraryStorageService>,
    events: broadcast::Sender<DownloadEvent>,
}

#[allow(dead_code)]
impl DownloadManager {
    pub fn new(
        file_transfer: Arc<dyn FileTransferService>,
        storage: Arc<dyn LibraryStorageService>,
    ) -> Self {
        let (events, _) = broadcast::channel(256);
        Self {
            file_transfer,
            storage,
            events,
        }
    }

    pub fn subscribe(&self) -> broadcast::Receiver<DownloadEvent> {
        self.events.subscribe()
    }

    pub async fn start(&self) -> AppResult<()> {
        todo!()
    }

    pub async fn enqueue_blobs(&self, blob_ids: Vec<BlobId>) -> AppResult<DownloadJobId> {
        let _ = blob_ids;
        todo!()
    }

    pub async fn enqueue_artwork(&self, blob_ids: Vec<BlobId>) -> AppResult<DownloadJobId> {
        let _ = blob_ids;
        todo!()
    }

    pub async fn download_initial_database(
        &self,
        peer: PairedPeer,
        destination: PathBuf,
    ) -> AppResult<PathBuf> {
        self.download_initial_database_with_events(peer, destination, |_| {})
            .await
    }

    pub async fn download_initial_database_with_events(
        &self,
        peer: PairedPeer,
        destination: PathBuf,
        on_event: impl Fn(DownloadEvent) + Send + 'static,
    ) -> AppResult<PathBuf> {
        eprintln!(
            "[tape-app] initial database download requested peer={} address={} destination={}",
            peer.node_id.0,
            peer.replication_address,
            destination.display()
        );
        let mut events = self.file_transfer.subscribe();
        let transfer_id = self
            .file_transfer
            .enqueue(FileTransferRequest {
                idempotency_key: Some(format!("initial-db:{}", peer.node_id.0)),
                peer: FileTransferPeer {
                    peer_id: PeerId(peer.node_id.0.clone()),
                    address: peer.replication_address.to_string(),
                },
                kind: FileTransferKind::InitialDatabase,
                payload: FileTransferPayload::FetchDatabase,
                output_path: destination.clone(),
            })
            .await?;
        let job_id = DownloadJobId(transfer_id.0.clone());
        eprintln!(
            "[tape-app] initial database download enqueued job={}",
            job_id.0
        );

        loop {
            match events.recv().await {
                Ok(crate::FileTransferEvent::Progress {
                    id,
                    received_bytes,
                    total_bytes,
                }) if id == transfer_id => {
                    let progress = ProgressViewModel {
                        completed: received_bytes,
                        total: total_bytes.unwrap_or(received_bytes.max(1)),
                    };
                    let event = DownloadEvent::Progress {
                        id: job_id.clone(),
                        progress,
                    };
                    let _ = self.events.send(event.clone());
                    on_event(event);
                }
                Ok(crate::FileTransferEvent::Changed(snapshot)) if snapshot.id == transfer_id => {
                    eprintln!(
                        "[tape-app] initial database download state job={} state={:?}",
                        transfer_id.0, snapshot.state
                    );
                    let state = match snapshot.state {
                        FileTransferState::Pending => DownloadJobState::Pending,
                        FileTransferState::Running => DownloadJobState::Running,
                        FileTransferState::WaitingForConnection => {
                            DownloadJobState::WaitingForConnection
                        }
                        FileTransferState::Completed => {
                            let event = DownloadEvent::JobChanged(DownloadJobSnapshot {
                                id: job_id.clone(),
                                state: DownloadJobState::Completed(Vec::new()),
                                blobs: Vec::new(),
                                progress: snapshot.received_bytes.zip(snapshot.total_bytes).map(
                                    |(completed, total)| ProgressViewModel { completed, total },
                                ),
                            });
                            let _ = self.events.send(event.clone());
                            on_event(event);
                            return Ok(snapshot.output_path.unwrap_or(destination));
                        }
                        FileTransferState::Failed => {
                            let message = snapshot
                                .last_error
                                .unwrap_or_else(|| "initial database download failed".to_owned());
                            let event = DownloadEvent::JobChanged(DownloadJobSnapshot {
                                id: job_id.clone(),
                                state: DownloadJobState::Failed(message.clone()),
                                blobs: Vec::new(),
                                progress: None,
                            });
                            let _ = self.events.send(event.clone());
                            on_event(event);
                            return Err(AppError::new(message));
                        }
                        FileTransferState::Cancelled => {
                            let event = DownloadEvent::JobChanged(DownloadJobSnapshot {
                                id: job_id.clone(),
                                state: DownloadJobState::Cancelled,
                                blobs: Vec::new(),
                                progress: None,
                            });
                            let _ = self.events.send(event.clone());
                            on_event(event);
                            return Err(AppError::new("initial database download was cancelled"));
                        }
                    };
                    let event = DownloadEvent::JobChanged(DownloadJobSnapshot {
                        id: job_id.clone(),
                        state,
                        blobs: Vec::new(),
                        progress: snapshot
                            .received_bytes
                            .zip(snapshot.total_bytes)
                            .map(|(completed, total)| ProgressViewModel { completed, total }),
                    });
                    let _ = self.events.send(event.clone());
                    on_event(event);
                }
                Ok(_) => {}
                Err(_) => {
                    return Err(AppError::new(
                        "initial database download event stream closed",
                    ));
                }
            }
        }
    }

    pub async fn download_missing_artworks(
        &self,
        library: &Library,
        peer: PairedPeer,
    ) -> AppResult<Vec<DownloadedBlob>> {
        self.download_missing_artworks_with_events(library, peer, |_| {})
            .await
    }

    pub async fn download_missing_artworks_with_events(
        &self,
        library: &Library,
        peer: PairedPeer,
        on_event: impl Fn(DownloadEvent) + Send + 'static,
    ) -> AppResult<Vec<DownloadedBlob>> {
        let blob_ids = library
            .catalog
            .missing_artwork_blob_ids()
            .await
            .map_err(catalog_error)?;
        let job_id = DownloadJobId(format!("artwork:{}", peer.node_id.0));
        eprintln!(
            "[tape-app] missing artwork download requested peer={} address={} blobs={}",
            peer.node_id.0,
            peer.replication_address,
            blob_ids.len()
        );

        let started = DownloadEvent::JobChanged(DownloadJobSnapshot {
            id: job_id.clone(),
            state: DownloadJobState::Running,
            blobs: blob_ids.clone(),
            progress: Some(ProgressViewModel {
                completed: 0,
                total: blob_ids.len() as u64,
            }),
        });
        let _ = self.events.send(started.clone());
        on_event(started);

        if blob_ids.is_empty() {
            let completed = DownloadEvent::JobChanged(DownloadJobSnapshot {
                id: job_id,
                state: DownloadJobState::Completed(Vec::new()),
                blobs: Vec::new(),
                progress: Some(ProgressViewModel {
                    completed: 0,
                    total: 0,
                }),
            });
            let _ = self.events.send(completed.clone());
            on_event(completed);
            return Ok(Vec::new());
        }

        self.storage.ensure_roots().await?;
        let mut transport = match TcpJsonTransport::connect(peer.replication_address).await {
            Ok(transport) => transport,
            Err(error) => {
                let message = format!("artwork download connect failed: {}", error.message);
                self.publish_download_failure(&job_id, &blob_ids, message.clone(), &on_event);
                return Err(AppError::new(message));
            }
        };

        let mut downloaded = Vec::new();
        let mut missing_remote_blobs = 0usize;
        let total = blob_ids.len() as u64;

        for (index, blob_id) in blob_ids.iter().enumerate() {
            library
                .catalog
                .upsert_blob_entry(BlobCacheEntry {
                    blob_id: blob_id.clone(),
                    status: BlobCacheStatus::Downloading,
                    local_path: None,
                    size_bytes: None,
                })
                .await
                .map_err(catalog_error)?;

            match transport
                .fetch_blob(FetchBlob {
                    blob_id: blob_id.clone(),
                })
                .await
            {
                Ok(payload) => {
                    let path = match write_downloaded_artwork(
                        self.storage.as_ref(),
                        &payload.blob_id,
                        payload.file_extension.as_deref(),
                        payload.size_bytes,
                        &payload.base64_data,
                    )
                    .await
                    {
                        Ok(path) => path,
                        Err(error) => {
                            library
                                .catalog
                                .upsert_blob_entry(BlobCacheEntry {
                                    blob_id: blob_id.clone(),
                                    status: BlobCacheStatus::Missing,
                                    local_path: None,
                                    size_bytes: None,
                                })
                                .await
                                .map_err(catalog_error)?;
                            self.publish_download_failure(
                                &job_id,
                                &blob_ids,
                                error.message.clone(),
                                &on_event,
                            );
                            return Err(error);
                        }
                    };
                    library
                        .catalog
                        .upsert_blob_entry(BlobCacheEntry {
                            blob_id: payload.blob_id.clone(),
                            status: BlobCacheStatus::Present,
                            local_path: Some(path.clone()),
                            size_bytes: Some(payload.size_bytes),
                        })
                        .await
                        .map_err(catalog_error)?;
                    downloaded.push(DownloadedBlob {
                        blob_id: payload.blob_id,
                        path,
                    });
                }
                Err(error) if is_missing_remote_blob_error(&error.message) => {
                    missing_remote_blobs += 1;
                    library
                        .catalog
                        .upsert_blob_entry(BlobCacheEntry {
                            blob_id: blob_id.clone(),
                            status: BlobCacheStatus::Missing,
                            local_path: None,
                            size_bytes: None,
                        })
                        .await
                        .map_err(catalog_error)?;
                }
                Err(error) => {
                    library
                        .catalog
                        .upsert_blob_entry(BlobCacheEntry {
                            blob_id: blob_id.clone(),
                            status: BlobCacheStatus::Missing,
                            local_path: None,
                            size_bytes: None,
                        })
                        .await
                        .map_err(catalog_error)?;
                    let message = format!("artwork download failed: {}", error.message);
                    self.publish_download_failure(&job_id, &blob_ids, message.clone(), &on_event);
                    return Err(AppError::new(message));
                }
            }

            let progress = ProgressViewModel {
                completed: index as u64 + 1,
                total,
            };
            let event = DownloadEvent::Progress {
                id: job_id.clone(),
                progress,
            };
            let _ = self.events.send(event.clone());
            on_event(event);
        }

        eprintln!(
            "[tape-app] missing artwork download finished peer={} downloaded={} missing_remote={}",
            peer.node_id.0,
            downloaded.len(),
            missing_remote_blobs
        );
        let completed = DownloadEvent::JobChanged(DownloadJobSnapshot {
            id: job_id,
            state: DownloadJobState::Completed(downloaded.clone()),
            blobs: blob_ids,
            progress: Some(ProgressViewModel {
                completed: total,
                total,
            }),
        });
        let _ = self.events.send(completed.clone());
        on_event(completed);
        Ok(downloaded)
    }

    pub async fn cancel(&self, job_id: DownloadJobId) -> AppResult<()> {
        let _ = job_id;
        todo!()
    }

    pub async fn retry(&self, job_id: DownloadJobId) -> AppResult<()> {
        let _ = job_id;
        todo!()
    }

    pub async fn jobs(&self) -> AppResult<Vec<DownloadJobSnapshot>> {
        todo!()
    }

    fn publish_download_failure(
        &self,
        job_id: &DownloadJobId,
        blob_ids: &[BlobId],
        message: String,
        on_event: &impl Fn(DownloadEvent),
    ) {
        let event = DownloadEvent::JobChanged(DownloadJobSnapshot {
            id: job_id.clone(),
            state: DownloadJobState::Failed(message),
            blobs: blob_ids.to_vec(),
            progress: None,
        });
        let _ = self.events.send(event.clone());
        on_event(event);
    }
}

async fn write_downloaded_artwork(
    storage: &dyn LibraryStorageService,
    blob_id: &BlobId,
    file_extension: Option<&str>,
    size_bytes: u64,
    base64_data: &str,
) -> AppResult<PathBuf> {
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(base64_data.as_bytes())
        .map_err(|error| AppError::new(format!("failed to decode artwork blob: {error}")))?;
    verify_blob_hash(blob_id, &bytes)?;
    if bytes.len() as u64 != size_bytes {
        return Err(AppError::new(format!(
            "artwork blob {} size mismatch: expected {} bytes, got {}",
            blob_id.0,
            size_bytes,
            bytes.len()
        )));
    }

    let path = storage.artwork_original_path(blob_id, file_extension);
    write_file_atomically(&path, &bytes).await?;
    write_artwork_thumbnails(storage, blob_id, &bytes).await?;
    Ok(path)
}

async fn write_file_atomically(path: &Path, bytes: &[u8]) -> AppResult<()> {
    if let Some(parent) = path.parent() {
        tokio::fs::create_dir_all(parent).await.map_err(|error| {
            AppError::new(format!(
                "failed to create artwork directory {}: {error}",
                parent.display()
            ))
        })?;
    }
    let temp_path = path.with_extension(format!(
        "{}.part",
        path.extension()
            .and_then(|extension| extension.to_str())
            .unwrap_or("blob")
    ));
    tokio::fs::write(&temp_path, bytes).await.map_err(|error| {
        AppError::new(format!(
            "failed to write artwork temp file {}: {error}",
            temp_path.display()
        ))
    })?;
    tokio::fs::rename(&temp_path, path).await.map_err(|error| {
        AppError::new(format!(
            "failed to commit artwork file {}: {error}",
            path.display()
        ))
    })?;
    Ok(())
}

async fn write_artwork_thumbnails(
    storage: &dyn LibraryStorageService,
    blob_id: &BlobId,
    bytes: &[u8],
) -> AppResult<()> {
    let specs = storage.artwork_thumbnail_specs();
    if specs.is_empty() {
        return Ok(());
    }
    let image = match image::load_from_memory(bytes) {
        Ok(image) => image,
        Err(error) => {
            eprintln!(
                "[tape-app] skipping downloaded artwork thumbnails for blob_id={}: {error}",
                blob_id.0
            );
            return Ok(());
        }
    };
    for spec in specs {
        let path = storage.artwork_thumbnail_path(blob_id, spec);
        if path.exists() {
            continue;
        }
        if let Some(parent) = path.parent() {
            tokio::fs::create_dir_all(parent).await.map_err(|error| {
                AppError::new(format!(
                    "failed to create artwork thumbnail directory {}: {error}",
                    parent.display()
                ))
            })?;
        }
        let thumbnail = image.thumbnail(spec.edge_px, spec.edge_px);
        thumbnail
            .save_with_format(&path, image_format(spec.format))
            .map_err(|error| {
                AppError::new(format!(
                    "failed to write artwork thumbnail {}: {error}",
                    path.display()
                ))
            })?;
    }
    Ok(())
}

fn image_format(format: ArtworkImageFormat) -> image::ImageFormat {
    match format {
        ArtworkImageFormat::Jpeg => image::ImageFormat::Jpeg,
        ArtworkImageFormat::Png => image::ImageFormat::Png,
        ArtworkImageFormat::Webp => image::ImageFormat::WebP,
    }
}

fn verify_blob_hash(blob_id: &BlobId, bytes: &[u8]) -> AppResult<()> {
    let expected = blob_id
        .0
        .strip_prefix("blake3:")
        .ok_or_else(|| AppError::new(format!("unsupported blob identifier {}", blob_id.0)))?;
    let actual = blake3::hash(bytes).to_hex().to_string();
    if actual != expected {
        return Err(AppError::new(format!(
            "artwork blob {} failed integrity verification",
            blob_id.0
        )));
    }
    Ok(())
}

fn is_missing_remote_blob_error(message: &str) -> bool {
    message.contains("unknown blob")
        || message.contains("not available locally")
        || message.contains("has no local path")
}

fn catalog_error(error: tape_catalog::CatalogError) -> AppError {
    AppError::new(format!("catalog error: {error:?}"))
}

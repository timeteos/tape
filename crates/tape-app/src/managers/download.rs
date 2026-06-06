use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use tape_catalog::{BlobCacheEntry, BlobCacheStatus};
use tape_replication::PairedPeer;
use tokio::sync::{Mutex, broadcast};

use crate::file_transfer::{
    FileTransferDataType, FileTransferEvent, FileTransferId, FileTransferPeer,
    FileTransferRequests, FileTransferService, FileTransferSource, FileTransferState,
    TransferWatch,
};
use crate::library_storage::LibraryStorageService;
use crate::managers::{BlobTransferInput, ConfigStore, Library};
use crate::{AppError, AppResult, ProgressViewModel};

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct DownloadJobId(pub String);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DownloadJobKind {
    InitialDatabase,
    Blob,
    Artwork,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DownloadJobState {
    Pending,
    Running,
    WaitingForConnection,
    Completed,
    Failed(String),
    Cancelled,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DownloadJobSnapshot {
    pub id: DownloadJobId,
    pub kind: DownloadJobKind,
    pub state: DownloadJobState,
    pub total_items: u64,
    pub completed_items: u64,
    pub downloaded_items: u64,
    pub already_present_items: u64,
    pub missing_remote_items: u64,
    pub failed_items: u64,
    pub progress: Option<ProgressViewModel>,
}

impl DownloadJobSnapshot {
    fn new(id: DownloadJobId, kind: DownloadJobKind, total_items: u64) -> Self {
        Self {
            id,
            kind,
            state: DownloadJobState::Pending,
            total_items,
            completed_items: 0,
            downloaded_items: 0,
            already_present_items: 0,
            missing_remote_items: 0,
            failed_items: 0,
            progress: None,
        }
    }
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
pub struct DownloadManager {
    inner: Arc<DownloadManagerInner>,
}

struct DownloadManagerInner {
    config_store: ConfigStore,
    file_transfer: Arc<dyn FileTransferService>,
    storage: Arc<dyn LibraryStorageService>,
    events: broadcast::Sender<DownloadEvent>,
    jobs: Mutex<BTreeMap<DownloadJobId, DownloadJobSnapshot>>,
}

impl DownloadManager {
    pub(crate) fn new(
        config_store: ConfigStore,
        file_transfer: Arc<dyn FileTransferService>,
        storage: Arc<dyn LibraryStorageService>,
    ) -> Self {
        let (events, _) = broadcast::channel(256);
        Self {
            inner: Arc::new(DownloadManagerInner {
                config_store,
                file_transfer,
                storage,
                events,
                jobs: Mutex::new(BTreeMap::new()),
            }),
        }
    }

    pub fn subscribe(&self) -> broadcast::Receiver<DownloadEvent> {
        self.inner.events.subscribe()
    }

    pub async fn start(&self) -> AppResult<()> {
        self.inner
            .config_store
            .reconcile_file_transfers(self.inner.file_transfer.as_ref())
            .await
    }

    pub async fn download_initial_database(&self, peer: PairedPeer) -> AppResult<PathBuf> {
        self.download_initial_database_with_events(peer, |_| {})
            .await
    }

    pub async fn download_initial_database_with_events(
        &self,
        peer: PairedPeer,
        on_event: impl Fn(DownloadEvent),
    ) -> AppResult<PathBuf> {
        let size_bytes = peer
            .library
            .as_ref()
            .map(|library| library.database_size_bytes)
            .ok_or_else(|| AppError::new("paired library is missing database size metadata"))?;
        let transfer_id = self
            .inner
            .config_store
            .enqueue_database_transfer(
                self.inner.file_transfer.as_ref(),
                file_transfer_peer(&peer),
                size_bytes,
            )
            .await?;
        let requests = self
            .inner
            .config_store
            .file_transfer_requests(&transfer_id)
            .await?;
        let watch = self.inner.file_transfer.subscribe(&transfer_id).await?;
        let destination = requests.file_requests[0].output_path.clone();
        self.wait_for_transfer(requests, watch, DownloadJobKind::InitialDatabase, &on_event)
            .await?;
        Ok(destination)
    }

    pub async fn download_missing_artworks_with_events(
        &self,
        library: &Library,
        peer: PairedPeer,
        on_event: impl Fn(DownloadEvent),
    ) -> AppResult<DownloadJobSnapshot> {
        let blobs = library
            .catalog
            .missing_artwork_blobs()
            .await
            .map_err(catalog_error)?
            .into_iter()
            .map(|blob| BlobTransferInput {
                blob_id: blob.blob_id,
                size_bytes: blob.size_bytes,
            })
            .collect::<Vec<_>>();

        if blobs.is_empty() {
            let snapshot = DownloadJobSnapshot {
                id: DownloadJobId(FileTransferId::new().0),
                kind: DownloadJobKind::Artwork,
                state: DownloadJobState::Completed,
                total_items: 0,
                completed_items: 0,
                downloaded_items: 0,
                already_present_items: 0,
                missing_remote_items: 0,
                failed_items: 0,
                progress: Some(ProgressViewModel {
                    completed: 0,
                    total: 0,
                }),
            };
            on_event(DownloadEvent::JobChanged(snapshot.clone()));
            return Ok(snapshot);
        }

        let transfer_id = self
            .inner
            .config_store
            .enqueue_blob_transfer(
                self.inner.file_transfer.as_ref(),
                self.inner.storage.as_ref(),
                file_transfer_peer(&peer),
                FileTransferDataType::Artwork,
                blobs,
            )
            .await?;
        let requests = self
            .inner
            .config_store
            .file_transfer_requests(&transfer_id)
            .await?;
        let watch = self.inner.file_transfer.subscribe(&transfer_id).await?;
        mark_requests_downloading(library, &requests).await?;
        let result = self
            .wait_for_transfer(requests.clone(), watch, DownloadJobKind::Artwork, &on_event)
            .await;
        reconcile_blob_requests(library, &requests).await?;
        result
    }

    pub async fn cancel(&self, job_id: DownloadJobId) -> AppResult<()> {
        self.inner
            .file_transfer
            .cancel(FileTransferId(job_id.0))
            .await
    }

    pub async fn retry(&self, job_id: DownloadJobId) -> AppResult<()> {
        Err(AppError::new(format!(
            "download job {} cannot be retried automatically yet",
            job_id.0
        )))
    }

    pub async fn jobs(&self) -> AppResult<Vec<DownloadJobSnapshot>> {
        Ok(self.inner.jobs.lock().await.values().cloned().collect())
    }

    async fn wait_for_transfer(
        &self,
        requests: FileTransferRequests,
        mut watch: TransferWatch,
        kind: DownloadJobKind,
        on_event: &impl Fn(DownloadEvent),
    ) -> AppResult<DownloadJobSnapshot> {
        let job_id = DownloadJobId(requests.transfer_id.0.clone());
        let mut snapshot =
            DownloadJobSnapshot::new(job_id.clone(), kind, requests.file_requests.len() as u64);
        self.record_snapshot(snapshot.clone(), on_event).await;

        loop {
            let event = watch.borrow_and_update().clone();
            self.inner.config_store.update_file_transfer(&event).await?;
            snapshot = self.apply_transfer_event(snapshot, event, on_event).await;

            match &snapshot.state {
                DownloadJobState::Completed => return Ok(snapshot),
                DownloadJobState::Failed(message) => {
                    return Err(AppError::new(message.clone()));
                }
                DownloadJobState::Cancelled => {
                    return Err(AppError::new(format!(
                        "download job {} was cancelled",
                        job_id.0
                    )));
                }
                DownloadJobState::Pending
                | DownloadJobState::Running
                | DownloadJobState::WaitingForConnection => {}
            }

            watch.changed().await.map_err(|_| {
                AppError::new(format!("download job {} event stream closed", job_id.0))
            })?;
        }
    }

    async fn apply_transfer_event(
        &self,
        mut snapshot: DownloadJobSnapshot,
        event: FileTransferEvent,
        on_event: &impl Fn(DownloadEvent),
    ) -> DownloadJobSnapshot {
        snapshot.state = match event.state {
            FileTransferState::Pending => DownloadJobState::Pending,
            FileTransferState::Running {
                received_bytes,
                total_bytes,
            } => {
                let progress = ProgressViewModel {
                    completed: received_bytes,
                    total: total_bytes,
                };
                snapshot.progress = Some(progress);
                let progress_event = DownloadEvent::Progress {
                    id: snapshot.id.clone(),
                    progress,
                };
                self.publish(progress_event.clone());
                on_event(progress_event);
                DownloadJobState::Running
            }
            FileTransferState::WaitingForConnection => DownloadJobState::WaitingForConnection,
            FileTransferState::Completed => {
                snapshot.completed_items = snapshot.total_items;
                snapshot.downloaded_items = snapshot.total_items;
                if snapshot.progress.is_none() {
                    snapshot.progress = Some(ProgressViewModel {
                        completed: snapshot.total_items,
                        total: snapshot.total_items,
                    });
                }
                DownloadJobState::Completed
            }
            FileTransferState::Failed => {
                snapshot.failed_items = snapshot
                    .total_items
                    .saturating_sub(snapshot.completed_items);
                DownloadJobState::Failed(
                    event
                        .last_error
                        .unwrap_or_else(|| "file transfer failed".to_owned()),
                )
            }
            FileTransferState::Cancelled => DownloadJobState::Cancelled,
        };
        self.record_snapshot(snapshot.clone(), on_event).await;
        snapshot
    }

    async fn record_snapshot(
        &self,
        snapshot: DownloadJobSnapshot,
        on_event: &impl Fn(DownloadEvent),
    ) {
        self.inner
            .jobs
            .lock()
            .await
            .insert(snapshot.id.clone(), snapshot.clone());
        let event = DownloadEvent::JobChanged(snapshot);
        self.publish(event.clone());
        on_event(event);
    }

    fn publish(&self, event: DownloadEvent) {
        let _ = self.inner.events.send(event);
    }
}

fn file_transfer_peer(peer: &PairedPeer) -> FileTransferPeer {
    FileTransferPeer {
        peer_id: tape_core::PeerId(peer.node_id.0.clone()),
        address: peer.replication_address.to_string(),
    }
}

async fn mark_requests_downloading(
    library: &Library,
    requests: &FileTransferRequests,
) -> AppResult<()> {
    for request in &requests.file_requests {
        let FileTransferSource::Blob(blob_id) = &request.source else {
            continue;
        };
        library
            .catalog
            .upsert_blob_entry(BlobCacheEntry {
                blob_id: blob_id.clone(),
                status: BlobCacheStatus::Downloading,
                local_path: None,
                size_bytes: Some(request.size_bytes),
            })
            .await
            .map_err(catalog_error)?;
    }
    Ok(())
}

async fn reconcile_blob_requests(
    library: &Library,
    requests: &FileTransferRequests,
) -> AppResult<()> {
    let mut entries = Vec::new();
    for request in &requests.file_requests {
        let FileTransferSource::Blob(blob_id) = &request.source else {
            continue;
        };
        let present = request.output_path.exists();
        entries.push(BlobCacheEntry {
            blob_id: blob_id.clone(),
            status: if present {
                BlobCacheStatus::Present
            } else {
                BlobCacheStatus::Missing
            },
            local_path: present.then(|| request.output_path.clone()),
            size_bytes: Some(request.size_bytes),
        });
    }
    library
        .catalog
        .upsert_blob_entries(entries)
        .await
        .map_err(catalog_error)
}

fn catalog_error(error: tape_catalog::CatalogError) -> AppError {
    AppError::new(format!("catalog error: {error:?}"))
}

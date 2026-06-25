use std::collections::{BTreeMap, BTreeSet};
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;

use tape_catalog::{BlobCacheEntry, BlobCacheStatus, KnownPeer};
use tape_core::TrackId;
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

    pub async fn start(&self, library: &Library) -> AppResult<()> {
        self.inner
            .config_store
            .reconcile_file_transfers(self.inner.file_transfer.as_ref())
            .await?;
        for transfer_id in self.inner.config_store.active_file_transfer_ids().await? {
            let requests = self
                .inner
                .config_store
                .file_transfer_requests(&transfer_id)
                .await?;
            let kind = match requests.data_type {
                FileTransferDataType::Database => continue,
                FileTransferDataType::Audio => DownloadJobKind::Blob,
                FileTransferDataType::Artwork => DownloadJobKind::Artwork,
            };
            let watch = self.inner.file_transfer.subscribe(&transfer_id).await?;
            let event = watch.borrow().clone();
            if matches!(
                event.state,
                FileTransferState::Completed
                    | FileTransferState::Failed
                    | FileTransferState::Cancelled
            ) {
                self.inner.config_store.update_file_transfer(&event).await?;
                reconcile_blob_requests(library, &requests).await?;
                continue;
            }
            mark_requests_downloading(library, &requests).await?;

            let manager = self.clone();
            let library = library.clone();
            tokio::spawn(async move {
                let result = manager
                    .wait_for_transfer(
                        requests.clone(),
                        watch,
                        kind,
                        requests.file_requests.len() as u64,
                        0,
                        &|_| {},
                    )
                    .await;
                if let Err(error) = reconcile_blob_requests(&library, &requests).await {
                    eprintln!(
                        "[tape-app] failed to reconcile resumed download {}: {}",
                        transfer_id.0, error.message
                    );
                }
                if let Err(error) = result {
                    eprintln!(
                        "[tape-app] resumed download {} failed: {}",
                        transfer_id.0, error.message
                    );
                }
            });
        }
        Ok(())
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
        self.wait_for_transfer(
            requests,
            watch,
            DownloadJobKind::InitialDatabase,
            1,
            0,
            &on_event,
        )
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
            .wait_for_transfer(
                requests.clone(),
                watch,
                DownloadJobKind::Artwork,
                requests.file_requests.len() as u64,
                0,
                &on_event,
            )
            .await;
        reconcile_blob_requests(library, &requests).await?;
        result
    }

    pub async fn download_tracks(
        &self,
        library: &Library,
        track_ids: Vec<TrackId>,
    ) -> AppResult<DownloadJobSnapshot> {
        self.download_tracks_with_events(library, track_ids, |_| {})
            .await
    }

    pub async fn download_tracks_with_events(
        &self,
        library: &Library,
        track_ids: Vec<TrackId>,
        on_event: impl Fn(DownloadEvent),
    ) -> AppResult<DownloadJobSnapshot> {
        if track_ids.is_empty() {
            let snapshot = completed_snapshot(DownloadJobKind::Blob, 0, 0);
            on_event(DownloadEvent::JobChanged(snapshot.clone()));
            return Ok(snapshot);
        }

        let peer = main_node_file_transfer_peer(library).await?;
        let mut seen_blobs = BTreeSet::new();
        let mut blobs = Vec::new();
        let mut already_present_items = 0_u64;

        for track_id in track_ids {
            let track = library
                .catalog
                .track(&track_id)
                .await
                .map_err(catalog_error)?
                .ok_or_else(|| AppError::new(format!("track {} does not exist", track_id.0)))?;
            if !seen_blobs.insert(track.blob_id.clone()) {
                continue;
            }

            let present = library
                .catalog
                .blob_entry(&track.blob_id)
                .await
                .map_err(catalog_error)?
                .is_some_and(|entry| {
                    entry.status == BlobCacheStatus::Present
                        && entry.local_path.is_some_and(|path| path.exists())
                });
            if present {
                already_present_items += 1;
            } else {
                blobs.push(BlobTransferInput {
                    blob_id: track.blob_id,
                    size_bytes: track.blob_size_bytes,
                });
            }
        }

        if blobs.is_empty() {
            let snapshot = completed_snapshot(
                DownloadJobKind::Blob,
                already_present_items,
                already_present_items,
            );
            on_event(DownloadEvent::JobChanged(snapshot.clone()));
            return Ok(snapshot);
        }

        let total_items = blobs.len() as u64 + already_present_items;
        let transfer_id = self
            .inner
            .config_store
            .enqueue_blob_transfer(
                self.inner.file_transfer.as_ref(),
                self.inner.storage.as_ref(),
                peer,
                FileTransferDataType::Audio,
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
            .wait_for_transfer(
                requests.clone(),
                watch,
                DownloadJobKind::Blob,
                total_items,
                already_present_items,
                &on_event,
            )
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
        total_items: u64,
        already_present_items: u64,
        on_event: &impl Fn(DownloadEvent),
    ) -> AppResult<DownloadJobSnapshot> {
        let job_id = DownloadJobId(requests.transfer_id.0.clone());
        let mut snapshot = DownloadJobSnapshot::new(job_id.clone(), kind, total_items);
        snapshot.completed_items = already_present_items;
        snapshot.already_present_items = already_present_items;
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
                snapshot.downloaded_items = snapshot
                    .total_items
                    .saturating_sub(snapshot.already_present_items);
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

fn completed_snapshot(
    kind: DownloadJobKind,
    total_items: u64,
    already_present_items: u64,
) -> DownloadJobSnapshot {
    DownloadJobSnapshot {
        id: DownloadJobId(FileTransferId::new().0),
        kind,
        state: DownloadJobState::Completed,
        total_items,
        completed_items: total_items,
        downloaded_items: total_items.saturating_sub(already_present_items),
        already_present_items,
        missing_remote_items: 0,
        failed_items: 0,
        progress: Some(ProgressViewModel {
            completed: total_items,
            total: total_items,
        }),
    }
}

fn file_transfer_peer(peer: &PairedPeer) -> FileTransferPeer {
    FileTransferPeer {
        peer_id: tape_core::PeerId(peer.node_id.0.clone()),
        address: peer.replication_address.to_string(),
    }
}

async fn main_node_file_transfer_peer(library: &Library) -> AppResult<FileTransferPeer> {
    let library_info = library
        .catalog
        .library_info()
        .await
        .map_err(catalog_error)?;
    let peer = library
        .catalog
        .known_peer(&library_info.main_node_id)
        .await
        .map_err(catalog_error)?
        .ok_or_else(|| AppError::new("the library main node is not paired"))?;
    let address = parse_address(
        peer.last_replication_address.as_deref(),
        "replication",
        &peer,
    )?;
    Ok(FileTransferPeer {
        peer_id: tape_core::PeerId(peer.node_id.0),
        address: address.to_string(),
    })
}

fn parse_address(address: Option<&str>, kind: &str, peer: &KnownPeer) -> AppResult<SocketAddr> {
    address
        .ok_or_else(|| AppError::new(format!("peer {} has no {kind} address", peer.node_id.0)))?
        .parse()
        .map_err(|error| {
            AppError::new(format!(
                "invalid {kind} address for peer {}: {error}",
                peer.node_id.0
            ))
        })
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

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::sync::Mutex as StdMutex;
    use std::time::SystemTime;

    use tape_catalog::{Catalog, CatalogConfig, KnownPeer};
    use tape_core::{DeviceId, NodeId, TrackRegistration, TrackSource};
    use tokio::sync::watch;

    use super::*;
    use crate::{ArtworkThumbnailSpec, FileTransferFuture, LibraryInfo, LibraryStorageFuture};

    #[tokio::test]
    async fn track_download_persists_platform_request_and_reconciles_catalog() {
        let tempdir = tempfile::tempdir().unwrap();
        let catalog = Catalog::create(CatalogConfig {
            db_path: tempdir.path().join("catalog.db"),
            device_id: DeviceId::from("device"),
            node_id: NodeId::from("main-node"),
            device_name: "Device".to_owned(),
            library_name: "Library".to_owned(),
        })
        .await
        .unwrap();
        let bytes = b"audio";
        let blob_id = tape_core::BlobId("blob:audio".to_owned());
        let track_id = TrackId::from("track");
        catalog
            .register_tracks(vec![TrackRegistration::minimal(
                track_id.clone(),
                blob_id.clone(),
                bytes.len() as u64,
                "Track",
                "artist",
                "Artist",
                TrackSource::RemoteBlob {
                    blob_id: blob_id.clone(),
                    node: NodeId::from("main-node"),
                },
            )])
            .await
            .unwrap();
        catalog
            .upsert_known_peer(&KnownPeer {
                node_id: NodeId::from("main-node"),
                device_id: DeviceId::from("main-device"),
                last_device_name: "Main".to_owned(),
                last_replication_address: Some("127.0.0.1:4040".to_owned()),
                last_pairing_address: None,
                last_seen_at_ms: None,
                last_reachable_at_ms: None,
                last_error: None,
            })
            .await
            .unwrap();

        let storage = Arc::new(TestStorage {
            root: tempdir.path().join("files"),
        });
        let library = Library::new(
            LibraryInfo {
                id: 1,
                name: "Library".to_owned(),
                created_at: SystemTime::now(),
                db_path: tempdir.path().join("catalog.db"),
                last_synced: None,
            },
            catalog,
            storage.clone(),
        );
        let transfer = Arc::new(CompletingTransfer::default());
        let manager = DownloadManager::new(
            ConfigStore::open(tempdir.path().join("config.db"))
                .await
                .unwrap(),
            transfer.clone(),
            storage,
        );

        let snapshot = manager
            .download_tracks(&library, vec![track_id])
            .await
            .unwrap();

        assert_eq!(snapshot.state, DownloadJobState::Completed);
        let request = transfer
            .requests
            .lock()
            .unwrap()
            .values()
            .next()
            .unwrap()
            .clone();
        assert_eq!(request.data_type, FileTransferDataType::Audio);
        assert_eq!(request.total_size_bytes, bytes.len() as u64);
        assert_eq!(
            request.file_requests[0].source,
            FileTransferSource::Blob(blob_id.clone())
        );
        let entry = library.catalog.blob_entry(&blob_id).await.unwrap().unwrap();
        assert_eq!(entry.status, BlobCacheStatus::Present);
        assert_eq!(
            entry.local_path,
            Some(request.file_requests[0].output_path.clone())
        );
    }

    #[derive(Default)]
    struct CompletingTransfer {
        requests: StdMutex<BTreeMap<FileTransferId, FileTransferRequests>>,
        events: StdMutex<BTreeMap<FileTransferId, watch::Sender<FileTransferEvent>>>,
    }

    impl FileTransferService for CompletingTransfer {
        fn subscribe<'a>(
            &'a self,
            transfer_id: &'a FileTransferId,
        ) -> FileTransferFuture<'a, AppResult<TransferWatch>> {
            Box::pin(async move {
                self.events
                    .lock()
                    .unwrap()
                    .get(transfer_id)
                    .map(watch::Sender::subscribe)
                    .ok_or_else(|| AppError::new("missing transfer"))
            })
        }

        fn enqueue<'a>(
            &'a self,
            requests: FileTransferRequests,
        ) -> FileTransferFuture<'a, AppResult<()>> {
            Box::pin(async move {
                for request in &requests.file_requests {
                    if let Some(parent) = request.output_path.parent() {
                        std::fs::create_dir_all(parent).unwrap();
                    }
                    std::fs::write(&request.output_path, b"audio").unwrap();
                }
                let event = FileTransferEvent {
                    state: FileTransferState::Completed,
                    transfer_id: requests.transfer_id.clone(),
                    source: None,
                    last_error: None,
                };
                let (tx, _) = watch::channel(event);
                self.events
                    .lock()
                    .unwrap()
                    .insert(requests.transfer_id.clone(), tx);
                self.requests
                    .lock()
                    .unwrap()
                    .insert(requests.transfer_id.clone(), requests);
                Ok(())
            })
        }

        fn cancel<'a>(
            &'a self,
            _transfer_id: FileTransferId,
        ) -> FileTransferFuture<'a, AppResult<()>> {
            Box::pin(async { Ok(()) })
        }

        fn reconcile<'a>(&'a self) -> FileTransferFuture<'a, AppResult<()>> {
            Box::pin(async { Ok(()) })
        }
    }

    struct TestStorage {
        root: PathBuf,
    }

    impl LibraryStorageService for TestStorage {
        fn ensure_roots<'a>(&'a self) -> LibraryStorageFuture<'a, AppResult<()>> {
            Box::pin(async move {
                std::fs::create_dir_all(&self.root).unwrap();
                Ok(())
            })
        }

        fn artwork_thumbnail_specs(&self) -> Vec<ArtworkThumbnailSpec> {
            Vec::new()
        }

        fn audio_path(&self, blob_id: &tape_core::BlobId, _extension: Option<&str>) -> PathBuf {
            self.root.join("audio").join(&blob_id.0)
        }

        fn audio_uri(&self, blob_id: &tape_core::BlobId, extension: Option<&str>) -> String {
            self.audio_path(blob_id, extension).display().to_string()
        }

        fn artwork_original_path(
            &self,
            blob_id: &tape_core::BlobId,
            _extension: Option<&str>,
        ) -> PathBuf {
            self.root.join("artwork").join(&blob_id.0)
        }

        fn artwork_original_uri(
            &self,
            blob_id: &tape_core::BlobId,
            extension: Option<&str>,
        ) -> String {
            self.artwork_original_path(blob_id, extension)
                .display()
                .to_string()
        }

        fn artwork_thumbnail_path(
            &self,
            blob_id: &tape_core::BlobId,
            spec: ArtworkThumbnailSpec,
        ) -> PathBuf {
            self.root
                .join("thumbs")
                .join(spec.edge_px.to_string())
                .join(&blob_id.0)
        }

        fn artwork_thumbnail_uri(
            &self,
            blob_id: &tape_core::BlobId,
            spec: ArtworkThumbnailSpec,
        ) -> String {
            self.artwork_thumbnail_path(blob_id, spec)
                .display()
                .to_string()
        }
    }
}

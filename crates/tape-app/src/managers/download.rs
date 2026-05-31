use std::path::PathBuf;
use std::sync::Arc;

use tape_core::{BlobId, PeerId};
use tape_replication::PairedPeer;
use tokio::sync::broadcast;

use crate::file_transfer::{
    FileTransferKind, FileTransferPayload, FileTransferPeer, FileTransferRequest,
    FileTransferService, FileTransferState,
};
use crate::library_storage::LibraryStorageService;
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
}

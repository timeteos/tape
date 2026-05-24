use std::path::PathBuf;
use std::sync::Arc;

use tape_core::BlobId;
use tokio::sync::broadcast;

use crate::file_transfer::FileTransferService;
use crate::library_storage::LibraryStorageService;
use crate::{AppResult, ProgressViewModel};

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

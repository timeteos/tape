use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;

use tape_core::{BlobId, PeerId};
use tokio::sync::watch;

use crate::AppResult;

pub type FileTransferFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;
pub type TransferWatch = watch::Receiver<FileTransferEvent>;

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FileTransferId(pub String);

impl FileTransferId {
    pub fn new() -> Self {
        Self(uuid::Uuid::new_v4().to_string())
    }
}

impl Default for FileTransferId {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileTransferPeer {
    pub peer_id: PeerId,
    pub address: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileTransferDataType {
    Database,
    Audio,
    Artwork,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileTransferSource {
    Database,
    Blob(BlobId),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileTransferRequest {
    pub source: FileTransferSource,
    pub size_bytes: u64,
    pub output_path: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileTransferRequests {
    pub transfer_id: FileTransferId,
    pub peer: FileTransferPeer,
    pub data_type: FileTransferDataType,
    pub total_size_bytes: u64,
    pub file_requests: Vec<FileTransferRequest>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileTransferState {
    Pending,
    Running {
        received_bytes: u64,
        total_bytes: u64,
    },
    WaitingForConnection,
    Completed,
    Failed,
    Cancelled,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileTransferEvent {
    pub state: FileTransferState,
    pub transfer_id: FileTransferId,
    pub source: Option<FileTransferSource>,
    pub last_error: Option<String>,
}

pub trait FileTransferService: Send + Sync {
    fn subscribe<'a>(
        &'a self,
        transfer_id: &'a FileTransferId,
    ) -> FileTransferFuture<'a, AppResult<TransferWatch>>;

    fn enqueue<'a>(
        &'a self,
        request: FileTransferRequests,
    ) -> FileTransferFuture<'a, AppResult<()>>;

    fn cancel<'a>(&'a self, transfer_id: FileTransferId) -> FileTransferFuture<'a, AppResult<()>>;

    fn reconcile<'a>(&'a self) -> FileTransferFuture<'a, AppResult<()>>;
}

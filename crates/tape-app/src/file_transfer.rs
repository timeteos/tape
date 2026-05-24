use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;

use tape_core::{BlobId, PeerId};
use tokio::sync::broadcast;

use crate::AppResult;

pub type FileTransferFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;
pub type FileTransferEventStream = broadcast::Receiver<FileTransferEvent>;

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FileTransferId(pub String);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileTransferPeer {
    pub peer_id: PeerId,
    pub address: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileTransferKind {
    InitialDatabase,
    Blob,
    Artwork,
    MetadataSync,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileTransferRequest {
    pub idempotency_key: Option<String>,
    pub peer: FileTransferPeer,
    pub kind: FileTransferKind,
    pub payload: FileTransferPayload,
    pub output_path: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileTransferPayload {
    FetchDatabase,
    FetchBlob { blob_id: BlobId },
    FetchArtwork { blob_id: BlobId },
    ExchangeBytes { request_path: PathBuf },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileTransferState {
    Pending,
    Running,
    WaitingForConnection,
    Completed,
    Failed,
    Cancelled,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileTransferSnapshot {
    pub id: FileTransferId,
    pub kind: FileTransferKind,
    pub peer_id: PeerId,
    pub state: FileTransferState,
    pub received_bytes: Option<u64>,
    pub total_bytes: Option<u64>,
    pub output_path: Option<PathBuf>,
    pub last_error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileTransferEvent {
    Changed(FileTransferSnapshot),
    Progress {
        id: FileTransferId,
        received_bytes: u64,
        total_bytes: Option<u64>,
    },
}

pub trait FileTransferService: Send + Sync {
    fn subscribe(&self) -> FileTransferEventStream;

    fn enqueue<'a>(
        &'a self,
        request: FileTransferRequest,
    ) -> FileTransferFuture<'a, AppResult<FileTransferId>>;

    fn cancel<'a>(&'a self, id: FileTransferId) -> FileTransferFuture<'a, AppResult<()>>;

    fn snapshot<'a>(&'a self) -> FileTransferFuture<'a, AppResult<Vec<FileTransferSnapshot>>>;
}

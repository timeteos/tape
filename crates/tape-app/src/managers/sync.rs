use std::sync::Arc;

use tape_core::PeerId;
use tokio::sync::broadcast;

use crate::AppResult;
use crate::file_transfer::FileTransferService;

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SyncJobId(pub String);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SyncReason {
    Startup,
    Manual,
    LocalOperation,
    ConnectionRestored,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SyncJobState {
    Pending,
    Running,
    WaitingForConnection,
    Completed,
    Failed,
    Cancelled,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PeerSyncSnapshot {
    pub peer_id: PeerId,
    pub state: SyncJobState,
    pub last_error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SyncEvent {
    Started {
        job_id: SyncJobId,
        peer_id: PeerId,
        reason: SyncReason,
    },
    Finished {
        job_id: SyncJobId,
        peer_id: PeerId,
    },
    Failed {
        job_id: SyncJobId,
        peer_id: PeerId,
        message: String,
    },
    SkippedOffline {
        peer_id: PeerId,
        reason: SyncReason,
    },
}

#[derive(Clone)]
#[allow(dead_code)]
pub struct SyncManager {
    file_transfer: Arc<dyn FileTransferService>,
    events: broadcast::Sender<SyncEvent>,
}

#[allow(dead_code)]
impl SyncManager {
    pub fn new(file_transfer: Arc<dyn FileTransferService>) -> Self {
        let (events, _) = broadcast::channel(256);
        Self {
            file_transfer,
            events,
        }
    }

    pub fn subscribe(&self) -> broadcast::Receiver<SyncEvent> {
        self.events.subscribe()
    }

    pub async fn start(&self) -> AppResult<()> {
        todo!()
    }

    pub async fn sync_peer(&self, peer_id: PeerId, reason: SyncReason) -> AppResult<SyncJobId> {
        let _ = (peer_id, reason);
        todo!()
    }

    pub async fn sync_all(&self, reason: SyncReason) -> AppResult<Vec<SyncJobId>> {
        let _ = reason;
        todo!()
    }

    pub async fn status(&self) -> AppResult<Vec<PeerSyncSnapshot>> {
        todo!()
    }
}

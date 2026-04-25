use crate::PeerId;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReplicationTaskKind {
    Discover,
    Pair,
    SyncMetadata,
    DownloadTracks,
    ProbeStatus,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReplicationTaskState {
    Running,
    Completed,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReplicationProgress {
    pub completed: usize,
    pub total: Option<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReplicationTaskViewModel {
    pub id: String,
    pub kind: ReplicationTaskKind,
    pub state: ReplicationTaskState,
    pub peer_id: Option<PeerId>,
    pub progress: Option<ReplicationProgress>,
    pub message: Option<String>,
}

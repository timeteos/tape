use tape_core::{NodeId, PeerId};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PeerStatus {
    Available,
    Offline,
    Pairing,
    Syncing,
    Error,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PeerViewModel {
    pub peer_id: PeerId,
    pub node_id: NodeId,
    pub device_name: String,
    pub status: PeerStatus,
    pub last_seen_unix_ms: Option<i64>,
    pub last_sync_started_at_unix_ms: Option<i64>,
    pub last_sync_finished_at_unix_ms: Option<i64>,
    pub last_error: Option<String>,
}

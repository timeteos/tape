use serde::{Deserialize, Serialize};
use tape_app::{
    AllowConnectPhase, AllowConnectViewModel, ConnectLibraryPhase, ConnectLibraryViewModel,
    DiscoveredPeerViewModel, PeerStatus, PeerViewModel, ReplicationProgress, ReplicationTaskKind,
    ReplicationTaskState, ReplicationTaskViewModel, ReplicationViewModel,
};

use crate::MobileBridgeResult;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ConnectLibraryPhaseDto {
    Idle,
    Scanning,
    PeerFound,
    Pairing,
    Syncing,
    Connected,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiscoveredPeerDto {
    pub node_id: String,
    pub device_name: String,
    pub address: String,
    pub library_id: Option<String>,
    pub library_name: Option<String>,
    pub library_origin_node_id: Option<String>,
    pub library_created_at_unix_ms: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConnectLibraryDto {
    pub phase: ConnectLibraryPhaseDto,
    pub peer: Option<DiscoveredPeerDto>,
    pub code_len: u32,
    pub message: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AllowConnectPhaseDto {
    Idle,
    Advertising,
    AwaitingCode,
    Connecting,
    Connected,
    Expired,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PeerStatusDto {
    Available,
    Offline,
    Pairing,
    Syncing,
    Error,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PeerDto {
    pub peer_id: String,
    pub node_id: String,
    pub device_name: String,
    pub status: PeerStatusDto,
    pub last_seen_unix_ms: Option<i64>,
    pub last_sync_started_at_unix_ms: Option<i64>,
    pub last_sync_finished_at_unix_ms: Option<i64>,
    pub last_error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AllowConnectDto {
    pub phase: AllowConnectPhaseDto,
    pub code: Option<String>,
    pub expires_at_unix_ms: Option<i64>,
    pub connected_peer: Option<PeerDto>,
    pub message: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ReplicationTaskKindDto {
    Discover,
    Pair,
    SyncMetadata,
    DownloadTracks,
    ProbeStatus,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ReplicationTaskStateDto {
    Running,
    Completed,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReplicationProgressDto {
    pub completed: u32,
    pub total: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReplicationTaskDto {
    pub id: String,
    pub kind: ReplicationTaskKindDto,
    pub state: ReplicationTaskStateDto,
    pub peer_id: Option<String>,
    pub progress: Option<ReplicationProgressDto>,
    pub message: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReplicationViewDto {
    pub connect: ConnectLibraryDto,
    pub allow_connect: AllowConnectDto,
    pub peers: Vec<PeerDto>,
    pub active_tasks: Vec<ReplicationTaskDto>,
    pub last_error: Option<String>,
}

impl TryFrom<ReplicationViewModel> for ReplicationViewDto {
    type Error = crate::MobileBridgeError;

    fn try_from(value: ReplicationViewModel) -> MobileBridgeResult<Self> {
        Ok(Self {
            connect: value.connect.try_into()?,
            allow_connect: value.allow_connect.into(),
            peers: value.peers.into_iter().map(PeerDto::from).collect(),
            active_tasks: value
                .active_tasks
                .into_iter()
                .map(ReplicationTaskDto::try_from)
                .collect::<Result<_, _>>()?,
            last_error: value.last_error,
        })
    }
}

impl TryFrom<ConnectLibraryViewModel> for ConnectLibraryDto {
    type Error = crate::MobileBridgeError;

    fn try_from(value: ConnectLibraryViewModel) -> MobileBridgeResult<Self> {
        Ok(Self {
            phase: value.phase.into(),
            peer: value.peer.map(DiscoveredPeerDto::from),
            code_len: u32::try_from(value.code_len)?,
            message: value.message,
        })
    }
}

impl From<ConnectLibraryPhase> for ConnectLibraryPhaseDto {
    fn from(value: ConnectLibraryPhase) -> Self {
        match value {
            ConnectLibraryPhase::Idle => Self::Idle,
            ConnectLibraryPhase::Scanning => Self::Scanning,
            ConnectLibraryPhase::PeerFound => Self::PeerFound,
            ConnectLibraryPhase::Pairing => Self::Pairing,
            ConnectLibraryPhase::Syncing => Self::Syncing,
            ConnectLibraryPhase::Connected => Self::Connected,
            ConnectLibraryPhase::Failed => Self::Failed,
        }
    }
}

impl From<DiscoveredPeerViewModel> for DiscoveredPeerDto {
    fn from(value: DiscoveredPeerViewModel) -> Self {
        Self {
            node_id: value.node_id.0,
            device_name: value.device_name,
            address: value.address,
            library_id: value.library_id,
            library_name: value.library_name,
            library_origin_node_id: value.library_origin_node_id.map(|node_id| node_id.0),
            library_created_at_unix_ms: value.library_created_at_unix_ms,
        }
    }
}

impl From<AllowConnectViewModel> for AllowConnectDto {
    fn from(value: AllowConnectViewModel) -> Self {
        Self {
            phase: value.phase.into(),
            code: value.code,
            expires_at_unix_ms: value.expires_at_unix_ms,
            connected_peer: value.connected_peer.map(PeerDto::from),
            message: value.message,
        }
    }
}

impl From<AllowConnectPhase> for AllowConnectPhaseDto {
    fn from(value: AllowConnectPhase) -> Self {
        match value {
            AllowConnectPhase::Idle => Self::Idle,
            AllowConnectPhase::Advertising => Self::Advertising,
            AllowConnectPhase::AwaitingCode => Self::AwaitingCode,
            AllowConnectPhase::Connecting => Self::Connecting,
            AllowConnectPhase::Connected => Self::Connected,
            AllowConnectPhase::Expired => Self::Expired,
            AllowConnectPhase::Failed => Self::Failed,
        }
    }
}

impl From<PeerViewModel> for PeerDto {
    fn from(value: PeerViewModel) -> Self {
        Self {
            peer_id: value.peer_id.0,
            node_id: value.node_id.0,
            device_name: value.device_name,
            status: value.status.into(),
            last_seen_unix_ms: value.last_seen_unix_ms,
            last_sync_started_at_unix_ms: value.last_sync_started_at_unix_ms,
            last_sync_finished_at_unix_ms: value.last_sync_finished_at_unix_ms,
            last_error: value.last_error,
        }
    }
}

impl From<PeerStatus> for PeerStatusDto {
    fn from(value: PeerStatus) -> Self {
        match value {
            PeerStatus::Available => Self::Available,
            PeerStatus::Offline => Self::Offline,
            PeerStatus::Pairing => Self::Pairing,
            PeerStatus::Syncing => Self::Syncing,
            PeerStatus::Error => Self::Error,
        }
    }
}

impl TryFrom<ReplicationTaskViewModel> for ReplicationTaskDto {
    type Error = crate::MobileBridgeError;

    fn try_from(value: ReplicationTaskViewModel) -> MobileBridgeResult<Self> {
        Ok(Self {
            id: value.id,
            kind: value.kind.into(),
            state: value.state.into(),
            peer_id: value.peer_id.map(|peer_id| peer_id.0),
            progress: value
                .progress
                .map(ReplicationProgressDto::try_from)
                .transpose()?,
            message: value.message,
        })
    }
}

impl From<ReplicationTaskKind> for ReplicationTaskKindDto {
    fn from(value: ReplicationTaskKind) -> Self {
        match value {
            ReplicationTaskKind::Discover => Self::Discover,
            ReplicationTaskKind::Pair => Self::Pair,
            ReplicationTaskKind::SyncMetadata => Self::SyncMetadata,
            ReplicationTaskKind::DownloadTracks => Self::DownloadTracks,
            ReplicationTaskKind::ProbeStatus => Self::ProbeStatus,
        }
    }
}

impl From<ReplicationTaskState> for ReplicationTaskStateDto {
    fn from(value: ReplicationTaskState) -> Self {
        match value {
            ReplicationTaskState::Running => Self::Running,
            ReplicationTaskState::Completed => Self::Completed,
            ReplicationTaskState::Failed => Self::Failed,
        }
    }
}

impl TryFrom<ReplicationProgress> for ReplicationProgressDto {
    type Error = crate::MobileBridgeError;

    fn try_from(value: ReplicationProgress) -> MobileBridgeResult<Self> {
        Ok(Self {
            completed: u32::try_from(value.completed)?,
            total: value.total.map(u32::try_from).transpose()?,
        })
    }
}

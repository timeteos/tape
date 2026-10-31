use serde::{Deserialize, Serialize};
use tape_app::{
    PeerStatus, PeerViewModel, ProgressViewModel, ReplicationTaskViewModel, ReplicationViewModel,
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
        let peers = value
            .peers
            .iter()
            .cloned()
            .map(PeerDto::from)
            .collect::<Vec<_>>();
        let connect = ConnectLibraryDto {
            phase: connect_phase(&value),
            peer: value.peers.first().cloned().map(DiscoveredPeerDto::from),
            code_len: 0,
            message: value.last_error.clone(),
        };
        let allow_connect = AllowConnectDto {
            phase: if value.pairing_code.is_some() {
                AllowConnectPhaseDto::AwaitingCode
            } else {
                AllowConnectPhaseDto::Idle
            },
            code: value.pairing_code,
            expires_at_unix_ms: None,
            connected_peer: None,
            message: None,
        };
        let active_tasks = value
            .tasks
            .into_iter()
            .enumerate()
            .map(|(index, task)| ReplicationTaskDto::try_from((index, task)))
            .collect::<Result<_, _>>()?;

        Ok(Self {
            connect,
            allow_connect,
            peers,
            active_tasks,
            last_error: value.last_error,
        })
    }
}

impl From<PeerViewModel> for DiscoveredPeerDto {
    fn from(value: PeerViewModel) -> Self {
        Self {
            node_id: value.id,
            device_name: value.name,
            address: String::new(),
        }
    }
}

impl From<PeerViewModel> for PeerDto {
    fn from(value: PeerViewModel) -> Self {
        Self {
            peer_id: value.id.clone(),
            node_id: value.id,
            device_name: value.name,
            status: value.status.into(),
            last_seen_unix_ms: None,
            last_sync_started_at_unix_ms: None,
            last_sync_finished_at_unix_ms: None,
            last_error: None,
        }
    }
}

impl From<PeerStatus> for PeerStatusDto {
    fn from(value: PeerStatus) -> Self {
        match value {
            PeerStatus::Available => Self::Available,
            PeerStatus::Offline => Self::Offline,
            PeerStatus::Unknown => Self::Offline,
        }
    }
}

impl TryFrom<(usize, ReplicationTaskViewModel)> for ReplicationTaskDto {
    type Error = crate::MobileBridgeError;

    fn try_from(value: (usize, ReplicationTaskViewModel)) -> MobileBridgeResult<Self> {
        let (index, task) = value;
        Ok(Self {
            id: format!("task-{index}"),
            kind: ReplicationTaskKindDto::SyncMetadata,
            state: ReplicationTaskStateDto::Running,
            peer_id: None,
            progress: task
                .progress
                .map(ReplicationProgressDto::try_from)
                .transpose()?,
            message: Some(task.label),
        })
    }
}

impl TryFrom<ProgressViewModel> for ReplicationProgressDto {
    type Error = crate::MobileBridgeError;

    fn try_from(value: ProgressViewModel) -> MobileBridgeResult<Self> {
        Ok(Self {
            completed: u32::try_from(value.completed)?,
            total: Some(u32::try_from(value.total)?),
        })
    }
}

fn connect_phase(value: &ReplicationViewModel) -> ConnectLibraryPhaseDto {
    if value.last_error.is_some() {
        ConnectLibraryPhaseDto::Failed
    } else if !value.tasks.is_empty() {
        ConnectLibraryPhaseDto::Syncing
    } else if !value.peers.is_empty() {
        ConnectLibraryPhaseDto::PeerFound
    } else if value.is_discovering {
        ConnectLibraryPhaseDto::Scanning
    } else {
        ConnectLibraryPhaseDto::Idle
    }
}

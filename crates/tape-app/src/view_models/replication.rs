use crate::{
    AllowConnectViewModel, ConnectLibraryViewModel, PeerViewModel, ReplicationTaskViewModel,
};

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ReplicationViewModel {
    pub connect: ConnectLibraryViewModel,
    pub allow_connect: AllowConnectViewModel,
    pub peers: Vec<PeerViewModel>,
    pub active_tasks: Vec<ReplicationTaskViewModel>,
    pub last_error: Option<String>,
}

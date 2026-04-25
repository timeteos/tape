use crate::DiscoveredPeerViewModel;

pub const PAIRING_CODE_LEN: usize = 6;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ConnectLibraryPhase {
    #[default]
    Idle,
    Scanning,
    PeerFound,
    Pairing,
    Syncing,
    Connected,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectLibraryViewModel {
    pub phase: ConnectLibraryPhase,
    pub peer: Option<DiscoveredPeerViewModel>,
    pub code_len: usize,
    pub message: Option<String>,
}

impl Default for ConnectLibraryViewModel {
    fn default() -> Self {
        Self {
            phase: ConnectLibraryPhase::Idle,
            peer: None,
            code_len: PAIRING_CODE_LEN,
            message: None,
        }
    }
}

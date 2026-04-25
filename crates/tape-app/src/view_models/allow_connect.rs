use crate::PeerViewModel;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AllowConnectPhase {
    #[default]
    Idle,
    Advertising,
    AwaitingCode,
    Connecting,
    Connected,
    Expired,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct AllowConnectViewModel {
    pub phase: AllowConnectPhase,
    pub code: Option<String>,
    pub expires_at_unix_ms: Option<i64>,
    pub connected_peer: Option<PeerViewModel>,
    pub message: Option<String>,
}

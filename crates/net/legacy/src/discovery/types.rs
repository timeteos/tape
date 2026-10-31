use std::net::SocketAddr;

use tape_core::{DeviceId, NodeId};
use tokio::sync::mpsc;
use tokio::task::JoinHandle;

pub const PAIRING_CODE_LEN: usize = 6;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdvertisedLibrary {
    pub library_id: String,
    pub name: String,
    pub origin_node_id: NodeId,
    pub created_at_unix_ms: Option<i64>,
    pub database_size_bytes: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiscoveredPeerService {
    Pairing,
    Replication,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscoveredPeer {
    pub node_id: NodeId,
    pub device_name: String,
    pub address: SocketAddr,
    pub service: DiscoveredPeerService,
    pub library: Option<AdvertisedLibrary>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DiscoveryEvent {
    PeerFound(DiscoveredPeer),
    PeerLost(NodeId),
}

pub struct Discovery {
    pub(crate) events: mpsc::UnboundedReceiver<DiscoveryEvent>,
    pub(crate) task: JoinHandle<()>,
}

impl Discovery {
    pub async fn next_event(&mut self) -> Option<DiscoveryEvent> {
        self.events.recv().await
    }
}

impl Drop for Discovery {
    fn drop(&mut self) {
        self.task.abort();
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PairingCode(pub String);

impl PairingCode {
    pub fn parse(input: impl AsRef<str>) -> Result<Self, crate::ReplicationError> {
        let normalized = normalize_pairing_code(input.as_ref());
        if normalized.len() != PAIRING_CODE_LEN {
            return Err(crate::ReplicationError::new(format!(
                "pairing code must be {PAIRING_CODE_LEN} characters"
            )));
        }
        if !normalized.chars().all(|ch| ch.is_ascii_alphanumeric()) {
            return Err(crate::ReplicationError::new(
                "pairing code must only contain ASCII letters and digits",
            ));
        }
        Ok(Self(normalized))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

pub fn normalize_pairing_code(input: &str) -> String {
    input
        .chars()
        .filter(|ch| !ch.is_ascii_whitespace())
        .map(|ch| ch.to_ascii_uppercase())
        .collect()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PairingSession {
    pub code: PairingCode,
    pub expires_at_unix_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PairedPeer {
    pub node_id: NodeId,
    pub device_id: DeviceId,
    pub device_name: String,
    pub pairing_address: SocketAddr,
    pub replication_address: SocketAddr,
    pub library: Option<AdvertisedLibrary>,
}

#[cfg(test)]
mod tests {
    use super::{PairingCode, normalize_pairing_code};

    #[test]
    fn pairing_code_parse_uppercases_and_removes_spaces() {
        let code = PairingCode::parse(" ab12 c3 ").expect("valid pairing code");

        assert_eq!(code.as_str(), "AB12C3");
    }

    #[test]
    fn pairing_code_parse_rejects_wrong_length() {
        let error = PairingCode::parse("ABC12").expect_err("short code must fail");

        assert!(error.message.contains("6 characters"));
    }

    #[test]
    fn pairing_code_parse_rejects_non_ascii_alphanumeric() {
        let error = PairingCode::parse("ABC12-").expect_err("punctuation must fail");

        assert!(error.message.contains("ASCII letters and digits"));
    }

    #[test]
    fn normalize_pairing_code_preserves_only_whitespace_special_case() {
        assert_eq!(normalize_pairing_code("a b\tc\n123"), "ABC123");
    }
}

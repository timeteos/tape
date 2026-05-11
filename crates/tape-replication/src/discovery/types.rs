use std::net::SocketAddr;

use tape_core::{DeviceId, NodeId};
use tokio::sync::mpsc;
use tokio::task::JoinHandle;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdvertisedLibrary {
    pub library_id: String,
    pub name: String,
    pub origin_node_id: NodeId,
    pub created_at_unix_ms: Option<i64>,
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

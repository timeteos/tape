use tape_core::NodeId;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscoveredPeerViewModel {
    pub node_id: NodeId,
    pub device_name: String,
    pub address: String,
}

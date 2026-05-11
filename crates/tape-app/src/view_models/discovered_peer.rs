use tape_core::NodeId;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscoveredPeerViewModel {
    pub node_id: NodeId,
    pub device_name: String,
    pub address: String,
    pub library_id: Option<String>,
    pub library_name: Option<String>,
    pub library_origin_node_id: Option<NodeId>,
    pub library_created_at_unix_ms: Option<i64>,
}

use tape_core::{DeviceId, NodeId, OpId, Operation};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PeerHello {
    pub device_id: DeviceId,
    pub node_id: NodeId,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PushOperations {
    pub sender: DeviceId,
    pub operations: Vec<Operation>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PushOperationsAck {
    pub accepted: Vec<OpId>,
}


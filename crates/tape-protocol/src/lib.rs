use serde::{Deserialize, Serialize};
use tape_core::{DeviceId, NodeId, OpId, Operation, VersionVector};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HelloRequest {
    pub device_id: DeviceId,
    pub node_id: NodeId,
    pub current_clock: VersionVector,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PeerHello {
    pub device_id: DeviceId,
    pub node_id: NodeId,
    pub current_clock: VersionVector,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PushOperations {
    pub sender_device_id: DeviceId,
    pub sender_node_id: NodeId,
    pub sender_clock: VersionVector,
    pub operations: Vec<Operation>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PushOperationsAck {
    pub accepted: Vec<OpId>,
    pub remote_clock: VersionVector,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PullOperations {
    pub sender_device_id: DeviceId,
    pub sender_node_id: NodeId,
    pub sender_clock: VersionVector,
    pub known_clock: VersionVector,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PullOperationsResponse {
    pub operations: Vec<Operation>,
    pub remote_clock: VersionVector,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FetchBlob {
    pub blob_id: tape_core::BlobId,
    pub size_bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FetchTrackArtwork {
    pub track_id: tape_core::TrackId,
    pub size_bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FetchDatabase {
    pub size_bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BlobPayload {
    pub blob_id: tape_core::BlobId,
    pub size_bytes: u64,
    pub file_extension: Option<String>,
    pub base64_data: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ControlRequest {
    Hello(HelloRequest),
    PushOperations(PushOperations),
    PullOperations(PullOperations),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ControlResponse {
    Hello(PeerHello),
    PushOperations(PushOperationsAck),
    PullOperations(PullOperationsResponse),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ReplicationRequest {
    Control(ControlRequest),
    FetchBlob(FetchBlob),
    FetchTrackArtwork(FetchTrackArtwork),
    FetchDatabase(FetchDatabase),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ReplicationResponse {
    Control(ControlResponse),
    Blob(BlobPayload),
    DatabaseHeader { size_bytes: u64 },
    Error { message: String },
}

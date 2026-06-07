use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use tape_catalog::Catalog;
use tape_core::PeerId;
use tape_protocol::{ControlRequest, ControlResponse};
use tokio::sync::watch;

use crate::{PairedPeer, PairingSession, ReplicationError};

pub type ConnectionFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;
pub type PeerWatch = watch::Receiver<ConnectionSnapshot>;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ConnectionSnapshot {
    pub peers: Vec<tape_core::PeerConnectionSnapshot>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BroadcastResponse {
    pub peer_id: PeerId,
    pub result: Result<ControlResponse, ReplicationError>,
}

pub trait ConnectionService: Send + Sync {
    /// Watches the complete current peer state. It is the authoritative UI source.
    fn watch_peers(&self) -> PeerWatch;

    /// Starts the inbound listener and local peer discovery for an active catalog.
    fn start<'a>(
        &'a self,
        catalog: Arc<Catalog>,
    ) -> ConnectionFuture<'a, Result<(), ReplicationError>>;

    fn start_pairing<'a>(
        &'a self,
    ) -> ConnectionFuture<'a, Result<PairingSession, ReplicationError>>;

    fn stop_pairing<'a>(&'a self) -> ConnectionFuture<'a, Result<(), ReplicationError>>;

    /// Replaces the paired-peer set managed by this service.
    fn set_peers<'a>(
        &'a self,
        peers: Vec<PairedPeer>,
    ) -> ConnectionFuture<'a, Result<(), ReplicationError>>;

    /// Sends one typed control request through the peer's shared session.
    fn request<'a>(
        &'a self,
        peer_id: PeerId,
        request: ControlRequest,
    ) -> ConnectionFuture<'a, Result<ControlResponse, ReplicationError>>;

    /// Sends one typed control request to every paired peer.
    fn broadcast<'a>(
        &'a self,
        request: ControlRequest,
    ) -> ConnectionFuture<'a, Vec<BroadcastResponse>>;
}

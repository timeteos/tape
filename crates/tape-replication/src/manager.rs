use std::marker::PhantomData;
use std::sync::Arc;

use tape_core::{DeviceId, NodeId, TrackId};
use tokio::sync::Mutex;

use crate::discovery::pairing::{self, PairingIdentity};
use crate::discovery::{MdnsAdvertisement, MdnsDiscovery, MdnsDiscoveryConfig, PairingServer};
use crate::{
    BlobDownloadSummary, DiscoveredPeer, Discovery, PairedPeer, PairingCode, PairingSession,
    ReplicationError, SyncSummary, TcpJsonTransport,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PeerReachability {
    Available,
    Offline,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReplicationManagerConfig {
    pub local_node_id: NodeId,
    pub device_id: DeviceId,
    pub device_name: String,
    pub mdns: MdnsDiscoveryConfig,
}

impl Default for ReplicationManagerConfig {
    fn default() -> Self {
        Self {
            local_node_id: NodeId::from("local-node"),
            device_id: DeviceId::from("local-device"),
            device_name: "Tape".to_owned(),
            mdns: MdnsDiscoveryConfig::default(),
        }
    }
}

pub struct ReplicationManager<Store> {
    inner: Arc<ReplicationManagerInner>,
    _store: PhantomData<fn() -> Store>,
}

struct ReplicationManagerInner {
    identity: PairingIdentity,
    mdns: MdnsDiscovery,
    pairing: Mutex<Option<ActivePairing>>,
}

struct ActivePairing {
    _server: PairingServer,
    _advertisement: MdnsAdvertisement,
}

impl<Store> Clone for ReplicationManager<Store> {
    fn clone(&self) -> Self {
        Self {
            inner: self.inner.clone(),
            _store: PhantomData,
        }
    }
}

impl<Store> Default for ReplicationManager<Store> {
    fn default() -> Self {
        Self::new()
    }
}

impl<Store> ReplicationManager<Store> {
    pub fn new() -> Self {
        Self::with_config(ReplicationManagerConfig::default())
            .expect("default replication manager config must be valid")
    }

    pub fn with_identity(
        local_node_id: impl Into<NodeId>,
        device_id: impl Into<DeviceId>,
        device_name: impl Into<String>,
    ) -> Result<Self, ReplicationError> {
        Self::with_config(ReplicationManagerConfig {
            local_node_id: local_node_id.into(),
            device_id: device_id.into(),
            device_name: device_name.into(),
            mdns: MdnsDiscoveryConfig::default(),
        })
    }

    pub fn with_config(config: ReplicationManagerConfig) -> Result<Self, ReplicationError> {
        Ok(Self {
            inner: Arc::new(ReplicationManagerInner {
                identity: PairingIdentity {
                    node_id: config.local_node_id,
                    device_id: config.device_id,
                    device_name: config.device_name,
                },
                mdns: MdnsDiscovery::new(config.mdns)?,
                pairing: Mutex::new(None),
            }),
            _store: PhantomData,
        })
    }

    pub async fn discover_peers(&self) -> Result<Discovery, ReplicationError> {
        self.inner.mdns.browse(self.inner.identity.node_id.clone())
    }

    pub async fn start_pairing_server(&self) -> Result<PairingSession, ReplicationError> {
        let server = PairingServer::start(self.inner.identity.clone()).await?;
        let advertisement = self
            .inner
            .mdns
            .advertise_pairing(&self.inner.identity, server.address.port())?;
        let session = server.session.clone();
        *self.inner.pairing.lock().await = Some(ActivePairing {
            _server: server,
            _advertisement: advertisement,
        });
        Ok(session)
    }

    pub async fn submit_pairing_code(
        &self,
        peer: DiscoveredPeer,
        code: PairingCode,
    ) -> Result<PairedPeer, ReplicationError> {
        pairing::submit_pairing_code(peer, code, self.inner.identity.clone()).await
    }

    pub async fn probe_peer(
        &self,
        peer: &PairedPeer,
    ) -> Result<PeerReachability, ReplicationError> {
        match TcpJsonTransport::connect(peer.address).await {
            Ok(_) => Ok(PeerReachability::Available),
            Err(_) => Ok(PeerReachability::Offline),
        }
    }

    pub async fn sync_metadata(&self, _peer: &PairedPeer) -> Result<SyncSummary, ReplicationError> {
        Err(ReplicationError::new(
            "metadata sync through ReplicationManager needs catalog wiring",
        ))
    }

    pub async fn download_tracks(
        &self,
        _peer: &PairedPeer,
        _tracks: Vec<TrackId>,
    ) -> Result<BlobDownloadSummary, ReplicationError> {
        Err(ReplicationError::new(
            "track download through ReplicationManager needs catalog/blob wiring",
        ))
    }
}

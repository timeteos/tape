use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};

use tape_catalog::Catalog;
use tape_core::{DeviceId, NodeId, PeerConnectionSnapshot, PeerId};
use tape_protocol::{ControlRequest, ControlResponse};
use tokio::sync::{mpsc, oneshot, watch};
use tokio::task::JoinHandle;

use super::service::{
    BroadcastResponse, ConnectionFuture, ConnectionService, ConnectionSnapshot, PeerWatch,
};
use super::session::{SessionCommand, run_session};
use crate::{
    DiscoveredPeerService, DiscoveryEvent, ReplicationManager, ReplicationManagerConfig,
    ReplicationServerHandle,
};
use crate::{PairedPeer, ReplicationError};

#[derive(Clone)]
pub struct RustConnectionService {
    inner: Arc<Inner>,
}

struct Inner {
    local_node_id: NodeId,
    device_id: DeviceId,
    manager: ReplicationManager,
    sessions: Mutex<BTreeMap<PeerId, PeerSession>>,
    snapshots: Arc<SnapshotStore>,
    background: tokio::sync::Mutex<Background>,
}

struct PeerSession {
    peer: PairedPeer,
    commands: mpsc::Sender<SessionCommand>,
    task: JoinHandle<()>,
}

#[derive(Default)]
struct Background {
    server: Option<ReplicationServerHandle>,
    discovery: Option<JoinHandle<()>>,
}

pub(super) struct SnapshotStore {
    peers: Mutex<BTreeMap<PeerId, PeerConnectionSnapshot>>,
    tx: watch::Sender<ConnectionSnapshot>,
}

impl RustConnectionService {
    pub fn with_identity(
        local_node_id: impl Into<NodeId>,
        device_id: impl Into<DeviceId>,
        device_name: impl Into<String>,
    ) -> Result<Self, ReplicationError> {
        Self::with_config(ReplicationManagerConfig {
            local_node_id: local_node_id.into(),
            device_id: device_id.into(),
            device_name: device_name.into(),
            mdns: Default::default(),
        })
    }

    pub fn with_config(config: ReplicationManagerConfig) -> Result<Self, ReplicationError> {
        let local_node_id = config.local_node_id.clone();
        let device_id = config.device_id.clone();
        let manager = ReplicationManager::with_config(config)?;
        let (tx, _) = watch::channel(ConnectionSnapshot::default());
        Ok(Self {
            inner: Arc::new(Inner {
                local_node_id,
                device_id,
                manager,
                sessions: Mutex::new(BTreeMap::new()),
                snapshots: Arc::new(SnapshotStore {
                    peers: Mutex::new(BTreeMap::new()),
                    tx,
                }),
                background: tokio::sync::Mutex::new(Background::default()),
            }),
        })
    }

    async fn request_inner(
        &self,
        peer_id: PeerId,
        request: ControlRequest,
    ) -> Result<ControlResponse, ReplicationError> {
        let commands = self
            .inner
            .sessions
            .lock()
            .map_err(lock_error)?
            .get(&peer_id)
            .map(|session| session.commands.clone())
            .ok_or_else(|| ReplicationError::new(format!("unknown peer {}", peer_id.0)))?;
        let (reply, response) = oneshot::channel();
        commands
            .send(SessionCommand::Request { request, reply })
            .await
            .map_err(|_| ReplicationError::new(format!("peer {} session stopped", peer_id.0)))?;
        response
            .await
            .map_err(|_| ReplicationError::new(format!("peer {} session stopped", peer_id.0)))?
    }

    fn replace_discovered_address(
        inner: &Arc<Inner>,
        node_id: &NodeId,
        address: std::net::SocketAddr,
    ) -> Result<(), ReplicationError> {
        let peer_id = PeerId::from(node_id.0.clone());
        let peers = {
            let sessions = inner.sessions.lock().map_err(lock_error)?;
            let Some(current) = sessions.get(&peer_id) else {
                return Ok(());
            };
            if current.peer.replication_address == address {
                return Ok(());
            }
            sessions
                .values()
                .map(|session| {
                    let mut peer = session.peer.clone();
                    if peer.node_id == *node_id {
                        peer.replication_address = address;
                    }
                    peer
                })
                .collect()
        };
        Self::set_peers_inner(inner, peers)
    }

    fn set_peers_inner(inner: &Arc<Inner>, peers: Vec<PairedPeer>) -> Result<(), ReplicationError> {
        let wanted = peers.iter().map(peer_id_for).collect::<BTreeSet<PeerId>>();
        let mut sessions = inner.sessions.lock().map_err(lock_error)?;
        sessions.retain(|peer_id, _| wanted.contains(peer_id));
        inner.snapshots.retain(&wanted)?;

        for peer in peers {
            let peer_id = peer_id_for(&peer);
            if sessions
                .get(&peer_id)
                .is_some_and(|session| session.peer == peer)
            {
                continue;
            }

            sessions.remove(&peer_id);
            inner.snapshots.add_peer(&peer)?;
            let (commands, command_rx) = mpsc::channel(32);
            let task = tokio::spawn(run_session(
                peer.clone(),
                inner.local_node_id.clone(),
                inner.device_id.clone(),
                command_rx,
                inner.snapshots.clone(),
            ));
            sessions.insert(
                peer_id,
                PeerSession {
                    peer,
                    commands,
                    task,
                },
            );
        }
        Ok(())
    }
}

impl ConnectionService for RustConnectionService {
    fn watch_peers(&self) -> PeerWatch {
        self.inner.snapshots.tx.subscribe()
    }

    fn start<'a>(
        &'a self,
        catalog: Arc<Catalog>,
    ) -> ConnectionFuture<'a, Result<(), ReplicationError>> {
        Box::pin(async move {
            let mut background = self.inner.background.lock().await;
            background.server = Some(self.inner.manager.start_replication_server(catalog).await?);
            if background.discovery.is_none() {
                let mut discovery = self.inner.manager.discover_peers().await?;
                let inner = Arc::downgrade(&self.inner);
                background.discovery = Some(tokio::spawn(async move {
                    while let Some(event) = discovery.next_event().await {
                        let Some(inner) = inner.upgrade() else {
                            break;
                        };
                        if let DiscoveryEvent::PeerFound(peer) = event
                            && peer.service == DiscoveredPeerService::Replication
                        {
                            let _ = RustConnectionService::replace_discovered_address(
                                &inner,
                                &peer.node_id,
                                peer.address,
                            );
                        }
                    }
                }));
            }
            Ok(())
        })
    }

    fn start_pairing<'a>(
        &'a self,
    ) -> ConnectionFuture<'a, Result<crate::PairingSession, ReplicationError>> {
        Box::pin(async move { self.inner.manager.start_pairing_server().await })
    }

    fn stop_pairing<'a>(&'a self) -> ConnectionFuture<'a, Result<(), ReplicationError>> {
        Box::pin(async move {
            self.inner.manager.stop_pairing_server().await;
            Ok(())
        })
    }

    fn set_peers<'a>(
        &'a self,
        peers: Vec<PairedPeer>,
    ) -> ConnectionFuture<'a, Result<(), ReplicationError>> {
        Box::pin(async move { Self::set_peers_inner(&self.inner, peers) })
    }

    fn request<'a>(
        &'a self,
        peer_id: PeerId,
        request: ControlRequest,
    ) -> ConnectionFuture<'a, Result<ControlResponse, ReplicationError>> {
        Box::pin(async move { self.request_inner(peer_id, request).await })
    }

    fn broadcast<'a>(
        &'a self,
        request: ControlRequest,
    ) -> ConnectionFuture<'a, Vec<BroadcastResponse>> {
        Box::pin(async move {
            let peer_ids = match self.inner.sessions.lock() {
                Ok(sessions) => sessions.keys().cloned().collect::<Vec<_>>(),
                Err(error) => {
                    return vec![BroadcastResponse {
                        peer_id: PeerId::from("connection-service"),
                        result: Err(ReplicationError::new(format!(
                            "connection service lock poisoned: {error}"
                        ))),
                    }];
                }
            };
            let mut responses = Vec::with_capacity(peer_ids.len());
            for peer_id in peer_ids {
                responses.push(BroadcastResponse {
                    result: self.request_inner(peer_id.clone(), request.clone()).await,
                    peer_id,
                });
            }
            responses
        })
    }
}

impl Drop for PeerSession {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl Drop for Background {
    fn drop(&mut self) {
        if let Some(task) = self.discovery.take() {
            task.abort();
        }
    }
}

impl SnapshotStore {
    pub(super) fn add_peer(&self, peer: &PairedPeer) -> Result<(), ReplicationError> {
        self.update(peer, tape_core::PeerConnectionState::Unknown, None)
    }

    pub(super) fn update(
        &self,
        peer: &PairedPeer,
        state: tape_core::PeerConnectionState,
        error: Option<String>,
    ) -> Result<(), ReplicationError> {
        let now = crate::unix_time_ms();
        let peer_id = peer_id_for(peer);
        let mut peers = self.peers.lock().map_err(lock_error)?;
        let previous = peers.get(&peer_id);
        let snapshot = PeerConnectionSnapshot {
            peer_id: peer_id.clone(),
            node_id: peer.node_id.clone(),
            device_name: peer.device_name.clone(),
            state,
            last_checked_at_unix_ms: Some(now),
            last_success_at_unix_ms: if state == tape_core::PeerConnectionState::Available {
                Some(now)
            } else {
                previous.and_then(|snapshot| snapshot.last_success_at_unix_ms)
            },
            last_error: error,
        };
        peers.insert(peer_id, snapshot);
        self.publish(&peers);
        Ok(())
    }

    fn retain(&self, wanted: &BTreeSet<PeerId>) -> Result<(), ReplicationError> {
        let mut peers = self.peers.lock().map_err(lock_error)?;
        peers.retain(|peer_id, _| wanted.contains(peer_id));
        self.publish(&peers);
        Ok(())
    }

    fn publish(&self, peers: &BTreeMap<PeerId, PeerConnectionSnapshot>) {
        self.tx.send_replace(ConnectionSnapshot {
            peers: peers.values().cloned().collect(),
        });
    }
}

fn peer_id_for(peer: &PairedPeer) -> PeerId {
    PeerId::from(peer.node_id.0.clone())
}

fn lock_error<T>(error: std::sync::PoisonError<T>) -> ReplicationError {
    ReplicationError::new(format!("connection service lock poisoned: {error}"))
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use tape_protocol::{HelloRequest, PeerHello, ReplicationRequest, ReplicationResponse};
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    use tokio::net::TcpListener;

    use super::*;
    use crate::{ControlRequest, ControlResponse, MdnsDiscoveryConfig};

    #[tokio::test]
    async fn requests_share_one_peer_connection() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let accepted = Arc::new(AtomicUsize::new(0));
        let server_accepted = accepted.clone();
        let server = tokio::spawn(async move {
            loop {
                let (stream, _) = listener.accept().await.unwrap();
                server_accepted.fetch_add(1, Ordering::SeqCst);
                tokio::spawn(async move {
                    let (read, mut write) = stream.into_split();
                    let mut lines = BufReader::new(read).lines();
                    while let Some(line) = lines.next_line().await.unwrap() {
                        let request: ReplicationRequest = serde_json::from_str(&line).unwrap();
                        let response = match request {
                            ReplicationRequest::Control(ControlRequest::Hello(_)) => {
                                ReplicationResponse::Control(ControlResponse::Hello(PeerHello {
                                    device_id: DeviceId::from("peer-device"),
                                    node_id: NodeId::from("peer-node"),
                                    current_clock: Default::default(),
                                }))
                            }
                            request => panic!("unexpected request: {request:?}"),
                        };
                        write
                            .write_all(serde_json::to_string(&response).unwrap().as_bytes())
                            .await
                            .unwrap();
                        write.write_all(b"\n").await.unwrap();
                    }
                });
            }
        });

        let service = RustConnectionService::with_config(ReplicationManagerConfig {
            local_node_id: NodeId::from("local-node"),
            device_id: DeviceId::from("local-device"),
            device_name: "Local".to_owned(),
            mdns: MdnsDiscoveryConfig {
                enabled: false,
                ..Default::default()
            },
        })
        .unwrap();
        let peer = PairedPeer {
            node_id: NodeId::from("peer-node"),
            device_id: DeviceId::from("peer-device"),
            device_name: "Peer".to_owned(),
            pairing_address: address,
            replication_address: address,
            library: None,
        };
        let mut peers = service.watch_peers();
        service.set_peers(vec![peer]).await.unwrap();

        tokio::time::timeout(std::time::Duration::from_secs(2), async {
            while !peers
                .borrow()
                .peers
                .iter()
                .any(|peer| peer.state == tape_core::PeerConnectionState::Available)
            {
                peers.changed().await.unwrap();
            }
        })
        .await
        .unwrap();

        let request = ControlRequest::Hello(HelloRequest {
            device_id: DeviceId::from("local-device"),
            node_id: NodeId::from("local-node"),
            current_clock: Default::default(),
        });
        let (first, second) = tokio::join!(
            service.request(PeerId::from("peer-node"), request.clone()),
            service.request(PeerId::from("peer-node"), request),
        );
        assert!(matches!(first, Ok(ControlResponse::Hello(_))));
        assert!(matches!(second, Ok(ControlResponse::Hello(_))));
        assert_eq!(accepted.load(Ordering::SeqCst), 1);

        server.abort();
    }
}

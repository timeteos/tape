use std::collections::BTreeMap;
use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use tape_core::{
    BlobId, ConnectionEvent, ConnectionProgress, ConnectionPurpose, DeviceId, NodeId,
    PeerConnectionSnapshot, PeerConnectionState, PeerId, TrackId, VersionVector,
};
use tokio::sync::{Mutex, RwLock, broadcast};
use tokio::task::JoinHandle;

use crate::{
    BlobPayload, FetchBlob, FetchTrackArtwork, HelloRequest, PairedPeer, PeerHello, PullOperations,
    PullOperationsResponse, PushOperations, PushOperationsAck, ReplicationError,
    ReplicationManager, ReplicationManagerConfig, ReplicationTransport, TcpJsonTransport,
};

const PROBE_INTERVAL: Duration = Duration::from_secs(8);
const PROBE_TIMEOUT: Duration = Duration::from_secs(2);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);
const TRANSFER_TIMEOUT: Duration = Duration::from_secs(120);

pub type ProgressSink = Arc<dyn Fn(ConnectionProgress) + Send + Sync>;
pub type ReplicationFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

pub trait ConnectionService: Send + Sync {
    fn subscribe(&self) -> broadcast::Receiver<ConnectionEvent>;

    fn status<'a>(
        &'a self,
        peer_id: PeerId,
    ) -> ReplicationFuture<'a, Option<PeerConnectionSnapshot>>;

    fn register_peer<'a>(
        &'a self,
        peer: PairedPeer,
    ) -> ReplicationFuture<'a, Result<(), ReplicationError>>;

    fn unregister_peer<'a>(
        &'a self,
        peer_id: PeerId,
    ) -> ReplicationFuture<'a, Result<(), ReplicationError>>;

    fn probe<'a>(
        &'a self,
        peer: PairedPeer,
    ) -> ReplicationFuture<'a, Result<PeerConnectionSnapshot, ReplicationError>>;

    fn hello<'a>(
        &'a self,
        peer: PairedPeer,
        request: HelloRequest,
        purpose: ConnectionPurpose,
    ) -> ReplicationFuture<'a, Result<PeerHello, ReplicationError>>;

    fn push_operations<'a>(
        &'a self,
        peer: PairedPeer,
        request: PushOperations,
    ) -> ReplicationFuture<'a, Result<PushOperationsAck, ReplicationError>>;

    fn pull_operations<'a>(
        &'a self,
        peer: PairedPeer,
        request: PullOperations,
    ) -> ReplicationFuture<'a, Result<PullOperationsResponse, ReplicationError>>;

    fn fetch_database<'a>(
        &'a self,
        peer: PairedPeer,
        destination: PathBuf,
        size_bytes: u64,
        progress: ProgressSink,
    ) -> ReplicationFuture<'a, Result<u64, ReplicationError>>;

    fn fetch_blob<'a>(
        &'a self,
        peer: PairedPeer,
        blob_id: BlobId,
        size_bytes: u64,
        blob_root: PathBuf,
        progress: ProgressSink,
    ) -> ReplicationFuture<'a, Result<BlobPayload, ReplicationError>>;

    fn fetch_track_artwork<'a>(
        &'a self,
        peer: PairedPeer,
        track_id: TrackId,
        size_bytes: u64,
        blob_root: PathBuf,
        progress: ProgressSink,
    ) -> ReplicationFuture<'a, Result<BlobPayload, ReplicationError>>;

    fn replication_manager(&self) -> Arc<ReplicationManager>;
}

#[derive(Clone)]
pub struct RustConnectionService {
    inner: Arc<RustConnectionServiceInner>,
}

struct RustConnectionServiceInner {
    manager: Arc<ReplicationManager>,
    local_node_id: NodeId,
    device_id: DeviceId,
    peers: RwLock<BTreeMap<PeerId, PairedPeer>>,
    snapshots: RwLock<BTreeMap<PeerId, PeerConnectionSnapshot>>,
    events: broadcast::Sender<ConnectionEvent>,
    background: Mutex<BackgroundTasks>,
}

#[derive(Default)]
struct BackgroundTasks {
    probe: Option<JoinHandle<()>>,
}

impl Drop for BackgroundTasks {
    fn drop(&mut self) {
        if let Some(task) = self.probe.take() {
            task.abort();
        }
    }
}

impl RustConnectionService {
    pub fn with_identity(
        local_node_id: impl Into<NodeId>,
        device_id: impl Into<DeviceId>,
        device_name: impl Into<String>,
    ) -> Result<Self, ReplicationError> {
        let local_node_id = local_node_id.into();
        let device_id = device_id.into();
        let manager = Arc::new(ReplicationManager::with_config(ReplicationManagerConfig {
            local_node_id: local_node_id.clone(),
            device_id: device_id.clone(),
            device_name: device_name.into(),
            mdns: Default::default(),
        })?);
        Ok(Self::new(manager, local_node_id, device_id))
    }

    pub fn new(
        manager: Arc<ReplicationManager>,
        local_node_id: impl Into<NodeId>,
        device_id: impl Into<DeviceId>,
    ) -> Self {
        let (events, _) = broadcast::channel(256);
        Self {
            inner: Arc::new(RustConnectionServiceInner {
                manager,
                local_node_id: local_node_id.into(),
                device_id: device_id.into(),
                peers: RwLock::new(BTreeMap::new()),
                snapshots: RwLock::new(BTreeMap::new()),
                events,
                background: Mutex::new(BackgroundTasks::default()),
            }),
        }
    }

    async fn ensure_background_tasks(&self) {
        let mut background = self.inner.background.lock().await;
        if background.probe.is_none() {
            let service = self.clone();
            background.probe = Some(tokio::spawn(async move {
                service.run_probe_loop().await;
            }));
        }
    }

    async fn run_probe_loop(self) {
        let mut interval = tokio::time::interval(PROBE_INTERVAL);
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);

        loop {
            interval.tick().await;
            let peers = self
                .inner
                .peers
                .read()
                .await
                .values()
                .cloned()
                .collect::<Vec<_>>();
            for peer in peers {
                let service = self.clone();
                tokio::spawn(async move {
                    let _ = service.probe_peer(peer).await;
                });
            }
        }
    }

    async fn probe_peer(
        &self,
        peer: PairedPeer,
    ) -> Result<PeerConnectionSnapshot, ReplicationError> {
        let peer_id = peer_id_for(&peer);
        let _ = self.inner.events.send(ConnectionEvent::RequestStarted {
            peer_id: peer_id.clone(),
            purpose: ConnectionPurpose::Probe,
        });

        let probe = async {
            let mut transport = TcpJsonTransport::connect(peer.replication_address).await?;
            let hello = transport
                .hello(HelloRequest {
                    device_id: self.inner.device_id.clone(),
                    node_id: self.inner.local_node_id.clone(),
                    current_clock: VersionVector::default(),
                })
                .await?;
            if hello.node_id == peer.node_id {
                Ok(())
            } else {
                Err(ReplicationError::new(format!(
                    "peer identity mismatch: expected {}, got {}",
                    peer.node_id.0, hello.node_id.0
                )))
            }
        };

        match tokio::time::timeout(PROBE_TIMEOUT, probe).await {
            Ok(Ok(())) => {
                let _ = self.inner.events.send(ConnectionEvent::RequestSucceeded {
                    peer_id,
                    purpose: ConnectionPurpose::Probe,
                });
                Ok(self.record_success(&peer).await)
            }
            Ok(Err(error)) => {
                let message = error.message;
                let _ = self.inner.events.send(ConnectionEvent::RequestFailed {
                    peer_id,
                    purpose: ConnectionPurpose::Probe,
                    message: message.clone(),
                });
                Ok(self.record_failure(&peer, message).await)
            }
            Err(_) => {
                let message = format!("probe timed out after {} seconds", PROBE_TIMEOUT.as_secs());
                let _ = self.inner.events.send(ConnectionEvent::RequestFailed {
                    peer_id,
                    purpose: ConnectionPurpose::Probe,
                    message: message.clone(),
                });
                Ok(self.record_failure(&peer, message).await)
            }
        }
    }

    async fn record_connecting(
        &self,
        peer: &PairedPeer,
        purpose: ConnectionPurpose,
    ) -> PeerConnectionSnapshot {
        let peer_id = peer_id_for(peer);
        let mut snapshot = self.current_or_new_snapshot(peer).await;
        snapshot.state = PeerConnectionState::Connecting;
        snapshot.last_checked_at_unix_ms = Some(unix_time_ms());
        snapshot.last_error = None;
        self.store_and_emit(snapshot.clone()).await;
        let _ = self
            .inner
            .events
            .send(ConnectionEvent::RequestStarted { peer_id, purpose });
        snapshot
    }

    async fn record_success(&self, peer: &PairedPeer) -> PeerConnectionSnapshot {
        let now = unix_time_ms();
        let mut snapshot = self.current_or_new_snapshot(peer).await;
        snapshot.state = PeerConnectionState::Available;
        snapshot.last_checked_at_unix_ms = Some(now);
        snapshot.last_success_at_unix_ms = Some(now);
        snapshot.last_error = None;
        self.store_and_emit(snapshot.clone()).await;
        snapshot
    }

    async fn record_failure(&self, peer: &PairedPeer, message: String) -> PeerConnectionSnapshot {
        let mut snapshot = self.current_or_new_snapshot(peer).await;
        snapshot.state = failure_state(&message);
        snapshot.last_checked_at_unix_ms = Some(unix_time_ms());
        snapshot.last_error = Some(message);
        self.store_and_emit(snapshot.clone()).await;
        snapshot
    }

    async fn current_or_new_snapshot(&self, peer: &PairedPeer) -> PeerConnectionSnapshot {
        let peer_id = peer_id_for(peer);
        self.inner
            .snapshots
            .read()
            .await
            .get(&peer_id)
            .cloned()
            .unwrap_or_else(|| PeerConnectionSnapshot {
                peer_id,
                node_id: peer.node_id.clone(),
                device_name: peer.device_name.clone(),
                state: PeerConnectionState::Unknown,
                last_checked_at_unix_ms: None,
                last_success_at_unix_ms: None,
                last_error: None,
            })
    }

    async fn store_and_emit(&self, snapshot: PeerConnectionSnapshot) {
        self.inner
            .snapshots
            .write()
            .await
            .insert(snapshot.peer_id.clone(), snapshot.clone());
        let _ = self
            .inner
            .events
            .send(ConnectionEvent::PeerStatus(snapshot));
    }

    async fn connect_transport(
        peer: &PairedPeer,
        timeout: Duration,
    ) -> Result<TcpJsonTransport, ReplicationError> {
        tokio::time::timeout(timeout, TcpJsonTransport::connect(peer.replication_address))
            .await
            .map_err(|_| {
                ReplicationError::new(format!(
                    "connection timed out after {} seconds",
                    timeout.as_secs()
                ))
            })?
            .map_err(ReplicationError::from)
    }

    fn request_failed(&self, peer_id: PeerId, purpose: ConnectionPurpose, message: String) {
        let _ = self.inner.events.send(ConnectionEvent::RequestFailed {
            peer_id,
            purpose,
            message,
        });
    }

    fn request_succeeded(&self, peer_id: PeerId, purpose: ConnectionPurpose) {
        let _ = self
            .inner
            .events
            .send(ConnectionEvent::RequestSucceeded { peer_id, purpose });
    }
}

impl ConnectionService for RustConnectionService {
    fn subscribe(&self) -> broadcast::Receiver<ConnectionEvent> {
        self.inner.events.subscribe()
    }

    fn status<'a>(
        &'a self,
        peer_id: PeerId,
    ) -> ReplicationFuture<'a, Option<PeerConnectionSnapshot>> {
        Box::pin(async move { self.inner.snapshots.read().await.get(&peer_id).cloned() })
    }

    fn register_peer<'a>(
        &'a self,
        peer: PairedPeer,
    ) -> ReplicationFuture<'a, Result<(), ReplicationError>> {
        Box::pin(async move {
            self.ensure_background_tasks().await;
            let peer_id = peer_id_for(&peer);
            self.inner
                .peers
                .write()
                .await
                .insert(peer_id.clone(), peer.clone());
            let mut snapshot = self.current_or_new_snapshot(&peer).await;
            snapshot.node_id = peer.node_id;
            snapshot.device_name = peer.device_name;
            self.store_and_emit(snapshot).await;
            Ok(())
        })
    }

    fn unregister_peer<'a>(
        &'a self,
        peer_id: PeerId,
    ) -> ReplicationFuture<'a, Result<(), ReplicationError>> {
        Box::pin(async move {
            self.inner.peers.write().await.remove(&peer_id);
            self.inner.snapshots.write().await.remove(&peer_id);
            Ok(())
        })
    }

    fn probe<'a>(
        &'a self,
        peer: PairedPeer,
    ) -> ReplicationFuture<'a, Result<PeerConnectionSnapshot, ReplicationError>> {
        Box::pin(async move { self.probe_peer(peer).await })
    }

    fn hello<'a>(
        &'a self,
        peer: PairedPeer,
        request: HelloRequest,
        purpose: ConnectionPurpose,
    ) -> ReplicationFuture<'a, Result<PeerHello, ReplicationError>> {
        Box::pin(async move {
            let peer_id = peer_id_for(&peer);
            self.record_connecting(&peer, purpose).await;
            let result = async {
                let mut transport = Self::connect_transport(&peer, REQUEST_TIMEOUT).await?;
                tokio::time::timeout(REQUEST_TIMEOUT, transport.hello(request))
                    .await
                    .map_err(|_| ReplicationError::new("hello request timed out"))?
                    .map_err(ReplicationError::from)
            }
            .await;
            match result {
                Ok(response) => {
                    self.record_success(&peer).await;
                    self.request_succeeded(peer_id, purpose);
                    Ok(response)
                }
                Err(error) => {
                    self.record_failure(&peer, error.message.clone()).await;
                    self.request_failed(peer_id, purpose, error.message.clone());
                    Err(error)
                }
            }
        })
    }

    fn push_operations<'a>(
        &'a self,
        peer: PairedPeer,
        request: PushOperations,
    ) -> ReplicationFuture<'a, Result<PushOperationsAck, ReplicationError>> {
        Box::pin(async move {
            let purpose = ConnectionPurpose::MetadataSync;
            let peer_id = peer_id_for(&peer);
            self.record_connecting(&peer, purpose).await;
            let result = async {
                let mut transport = Self::connect_transport(&peer, REQUEST_TIMEOUT).await?;
                tokio::time::timeout(REQUEST_TIMEOUT, transport.push_operations(request))
                    .await
                    .map_err(|_| ReplicationError::new("push operations request timed out"))?
                    .map_err(ReplicationError::from)
            }
            .await;
            match result {
                Ok(response) => {
                    self.record_success(&peer).await;
                    self.request_succeeded(peer_id, purpose);
                    Ok(response)
                }
                Err(error) => {
                    self.record_failure(&peer, error.message.clone()).await;
                    self.request_failed(peer_id, purpose, error.message.clone());
                    Err(error)
                }
            }
        })
    }

    fn pull_operations<'a>(
        &'a self,
        peer: PairedPeer,
        request: PullOperations,
    ) -> ReplicationFuture<'a, Result<PullOperationsResponse, ReplicationError>> {
        Box::pin(async move {
            let purpose = ConnectionPurpose::MetadataSync;
            let peer_id = peer_id_for(&peer);
            self.record_connecting(&peer, purpose).await;
            let result = async {
                let mut transport = Self::connect_transport(&peer, REQUEST_TIMEOUT).await?;
                tokio::time::timeout(REQUEST_TIMEOUT, transport.pull_operations(request))
                    .await
                    .map_err(|_| ReplicationError::new("pull operations request timed out"))?
                    .map_err(ReplicationError::from)
            }
            .await;
            match result {
                Ok(response) => {
                    self.record_success(&peer).await;
                    self.request_succeeded(peer_id, purpose);
                    Ok(response)
                }
                Err(error) => {
                    self.record_failure(&peer, error.message.clone()).await;
                    self.request_failed(peer_id, purpose, error.message.clone());
                    Err(error)
                }
            }
        })
    }

    fn fetch_database<'a>(
        &'a self,
        peer: PairedPeer,
        destination: PathBuf,
        size_bytes: u64,
        progress: ProgressSink,
    ) -> ReplicationFuture<'a, Result<u64, ReplicationError>> {
        Box::pin(async move {
            let purpose = ConnectionPurpose::InitialDatabaseFetch;
            let peer_id = peer_id_for(&peer);
            self.record_connecting(&peer, purpose).await;
            let result = async {
                let mut transport = Self::connect_transport(&peer, REQUEST_TIMEOUT).await?;
                tokio::time::timeout(TRANSFER_TIMEOUT, async {
                    transport
                        .fetch_database(&destination, size_bytes, move |received, total| {
                            progress(ConnectionProgress {
                                received_bytes: Some(received),
                                total_bytes: Some(total),
                            });
                        })
                        .await
                })
                .await
                .map_err(|_| ReplicationError::new("database transfer timed out"))?
                .map_err(ReplicationError::from)
            }
            .await;
            match result {
                Ok(size) => {
                    self.record_success(&peer).await;
                    self.request_succeeded(peer_id, purpose);
                    Ok(size)
                }
                Err(error) => {
                    self.record_failure(&peer, error.message.clone()).await;
                    self.request_failed(peer_id, purpose, error.message.clone());
                    Err(error)
                }
            }
        })
    }

    fn fetch_blob<'a>(
        &'a self,
        peer: PairedPeer,
        blob_id: BlobId,
        size_bytes: u64,
        _blob_root: PathBuf,
        progress: ProgressSink,
    ) -> ReplicationFuture<'a, Result<BlobPayload, ReplicationError>> {
        Box::pin(async move {
            let purpose = ConnectionPurpose::BlobDownload;
            let peer_id = peer_id_for(&peer);
            self.record_connecting(&peer, purpose).await;
            let result = async {
                let mut transport = Self::connect_transport(&peer, REQUEST_TIMEOUT).await?;
                tokio::time::timeout(
                    TRANSFER_TIMEOUT,
                    transport.fetch_blob(FetchBlob {
                        blob_id,
                        size_bytes,
                    }),
                )
                .await
                .map_err(|_| ReplicationError::new("blob download request timed out"))?
                .map_err(ReplicationError::from)
            }
            .await;
            match result {
                Ok(payload) => {
                    progress(ConnectionProgress {
                        received_bytes: Some(payload.size_bytes),
                        total_bytes: Some(payload.size_bytes),
                    });
                    self.record_success(&peer).await;
                    self.request_succeeded(peer_id, purpose);
                    Ok(payload)
                }
                Err(error) => {
                    self.record_failure(&peer, error.message.clone()).await;
                    self.request_failed(peer_id, purpose, error.message.clone());
                    Err(error)
                }
            }
        })
    }

    fn fetch_track_artwork<'a>(
        &'a self,
        peer: PairedPeer,
        track_id: TrackId,
        size_bytes: u64,
        _blob_root: PathBuf,
        progress: ProgressSink,
    ) -> ReplicationFuture<'a, Result<BlobPayload, ReplicationError>> {
        Box::pin(async move {
            let purpose = ConnectionPurpose::ArtworkDownload;
            let peer_id = peer_id_for(&peer);
            self.record_connecting(&peer, purpose).await;
            let result = async {
                let mut transport = Self::connect_transport(&peer, REQUEST_TIMEOUT).await?;
                tokio::time::timeout(
                    TRANSFER_TIMEOUT,
                    transport.fetch_track_artwork(FetchTrackArtwork {
                        track_id,
                        size_bytes,
                    }),
                )
                .await
                .map_err(|_| ReplicationError::new("artwork download request timed out"))?
                .map_err(ReplicationError::from)
            }
            .await;
            match result {
                Ok(payload) => {
                    progress(ConnectionProgress {
                        received_bytes: Some(payload.size_bytes),
                        total_bytes: Some(payload.size_bytes),
                    });
                    self.record_success(&peer).await;
                    self.request_succeeded(peer_id, purpose);
                    Ok(payload)
                }
                Err(error) => {
                    self.record_failure(&peer, error.message.clone()).await;
                    self.request_failed(peer_id, purpose, error.message.clone());
                    Err(error)
                }
            }
        })
    }

    fn replication_manager(&self) -> Arc<ReplicationManager> {
        self.inner.manager.clone()
    }
}

fn peer_id_for(peer: &PairedPeer) -> PeerId {
    PeerId::from(peer.node_id.0.clone())
}

fn unix_time_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as i64)
        .unwrap_or_default()
}

fn failure_state(message: &str) -> PeerConnectionState {
    let message = message.to_ascii_lowercase();
    if message.contains("timed out")
        || message.contains("timeout")
        || message.contains("refused")
        || message.contains("closed")
        || message.contains("unreachable")
        || message.contains("replication io error")
    {
        PeerConnectionState::Offline
    } else {
        PeerConnectionState::Degraded
    }
}

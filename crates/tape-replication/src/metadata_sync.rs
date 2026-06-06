use std::collections::BTreeSet;
use std::future::Future;
use std::net::SocketAddr;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use tape_catalog::{Catalog, KnownPeer, PeerReplicationState};
use tape_core::{ConnectionPurpose, NodeId, PeerConnectionState, PeerId, VersionVector};
use tokio::sync::{Mutex, broadcast};

use crate::{
    ConnectionService, HelloRequest, PairedPeer, PullOperations, PushOperations, ReplicationError,
    SyncSummary,
};

const LOCAL_OPERATION_DEBOUNCE_MS: i64 = 2_048; // sync is triggered 2 seconds after the last update
pub type MetadataSyncFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

pub trait MetadataSyncService: Send + Sync {
    fn subscribe(&self) -> broadcast::Receiver<MetadataSyncEvent>;

    fn start<'a>(&'a self) -> MetadataSyncFuture<'a, Result<(), ReplicationError>>;

    fn request_sync_all_available<'a>(
        &'a self,
        reason: MetadataSyncReason,
    ) -> MetadataSyncFuture<'a, Result<(), ReplicationError>>;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MetadataSyncEvent {
    Started {
        peer_id: PeerId,
        reason: MetadataSyncReason,
    },
    Finished {
        peer_id: PeerId,
        summary: SyncSummary,
    },
    Failed {
        peer_id: PeerId,
        reason: MetadataSyncReason,
        message: String,
    },
    SkippedOffline {
        peer_id: PeerId,
        reason: MetadataSyncReason,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MetadataSyncReason {
    LocalOperation,
    Manual,
    Startup,
}

#[derive(Clone)]
pub struct RustMetadataSyncService {
    inner: Arc<RustMetadataSyncServiceInner>,
}

struct RustMetadataSyncServiceInner {
    catalog: Arc<Catalog>,
    connection: Arc<dyn ConnectionService>,
    events: broadcast::Sender<MetadataSyncEvent>,
    started: AtomicBool,
    debounce_running: AtomicBool,
    last_operation_at_unix_ms: Arc<AtomicI64>,
    peer_state: Mutex<PeerSyncState>,
}

#[derive(Debug, Default)]
struct PeerSyncState {
    in_flight: BTreeSet<PeerId>,
    dirty_again: BTreeSet<PeerId>,
}

impl RustMetadataSyncService {
    pub fn new(catalog: Arc<Catalog>, connection: Arc<dyn ConnectionService>) -> Self {
        let (events, _) = broadcast::channel(256);
        Self {
            inner: Arc::new(RustMetadataSyncServiceInner {
                catalog,
                connection,
                events,
                started: AtomicBool::new(false),
                debounce_running: AtomicBool::new(false),
                last_operation_at_unix_ms: Arc::new(AtomicI64::new(0)),
                peer_state: Mutex::new(PeerSyncState::default()),
            }),
        }
    }

    fn start_inner(&self) {
        if self.inner.started.swap(true, Ordering::AcqRel) {
            return;
        }

        eprintln!("[tape-replication] metadata sync engine started");
        let mut operations = self.inner.catalog.subscribe_operations();
        let engine = self.clone();
        tokio::spawn(async move {
            loop {
                match operations.recv().await {
                    Ok(_event) => engine.note_local_operation(),
                    Err(broadcast::error::RecvError::Lagged(_)) => engine.note_local_operation(),
                    Err(broadcast::error::RecvError::Closed) => break,
                }
            }
        });
    }

    fn note_local_operation(&self) {
        self.inner
            .last_operation_at_unix_ms
            .store(unix_time_ms(), Ordering::Relaxed);

        if !self.inner.debounce_running.swap(true, Ordering::AcqRel) {
            eprintln!("[tape-replication] metadata sync debounce scheduled after local operation");
            let engine = self.clone();
            tokio::spawn(async move {
                engine.run_debounce_loop().await;
            });
        }
    }

    async fn run_debounce_loop(&self) {
        loop {
            tokio::time::sleep(Duration::from_millis(LOCAL_OPERATION_DEBOUNCE_MS as u64)).await;

            let now = unix_time_ms();
            let last = self.inner.last_operation_at_unix_ms.load(Ordering::Acquire);
            if now.saturating_sub(last) < LOCAL_OPERATION_DEBOUNCE_MS {
                continue;
            }

            self.inner.debounce_running.store(false, Ordering::Release);

            let last_after_release = self.inner.last_operation_at_unix_ms.load(Ordering::Acquire);
            if unix_time_ms().saturating_sub(last_after_release) < LOCAL_OPERATION_DEBOUNCE_MS {
                if !self.inner.debounce_running.swap(true, Ordering::AcqRel) {
                    continue;
                }
                break;
            }

            if let Err(error) = self
                .request_sync_all_available_inner(MetadataSyncReason::LocalOperation)
                .await
            {
                eprintln!(
                    "[tape-replication] local operation sync wakeup failed before dispatch: {}",
                    error.message
                );
            }
            eprintln!("[tape-replication] metadata sync debounce fired after quiet period");
            break;
        }
    }

    async fn request_sync_all_available_inner(
        &self,
        reason: MetadataSyncReason,
    ) -> Result<(), ReplicationError> {
        let peers = self.known_paired_peers().await?;
        eprintln!(
            "[tape-replication] metadata sync wakeup reason={reason:?} known_peers={}",
            peers.len()
        );
        for peer in peers {
            self.request_sync_inner(peer, reason).await?;
        }
        Ok(())
    }

    async fn request_sync_inner(
        &self,
        peer: PairedPeer,
        reason: MetadataSyncReason,
    ) -> Result<(), ReplicationError> {
        let peer_id = peer_id_for(&peer);
        if !self.peer_is_available(&peer_id).await {
            eprintln!(
                "[tape-replication] metadata sync skipped peer={} reason={reason:?}: peer not available",
                peer_id.0
            );
            let _ = self
                .inner
                .events
                .send(MetadataSyncEvent::SkippedOffline { peer_id, reason });
            return Ok(());
        }

        let mut peer_state = self.inner.peer_state.lock().await;
        if !peer_state.in_flight.insert(peer_id.clone()) {
            peer_state.dirty_again.insert(peer_id.clone());
            eprintln!(
                "[tape-replication] metadata sync coalesced peer={} reason={reason:?}: sync already running",
                peer_id.0
            );
            return Ok(());
        }
        drop(peer_state);

        eprintln!(
            "[tape-replication] metadata sync dispatched peer={} reason={reason:?}",
            peer_id.0
        );
        let engine = self.clone();
        tokio::spawn(async move {
            engine.run_peer_sync_loop(peer, reason).await;
        });
        Ok(())
    }

    async fn run_peer_sync_loop(&self, peer: PairedPeer, reason: MetadataSyncReason) {
        let peer_id = peer_id_for(&peer);
        loop {
            eprintln!(
                "[tape-replication] metadata sync starting peer={} reason={reason:?}",
                peer_id.0
            );
            let _ = self.inner.events.send(MetadataSyncEvent::Started {
                peer_id: peer_id.clone(),
                reason,
            });

            match self.sync_once(peer.clone()).await {
                Ok(summary) => {
                    eprintln!(
                        "[tape-replication] metadata sync finished peer={} pushed={} accepted={} pulled={}",
                        peer_id.0,
                        summary.pushed_operations,
                        summary.accepted_operations,
                        summary.pulled_operations
                    );
                    let _ = self.inner.events.send(MetadataSyncEvent::Finished {
                        peer_id: peer_id.clone(),
                        summary,
                    });
                }
                Err(error) => {
                    let _ = self.inner.events.send(MetadataSyncEvent::Failed {
                        peer_id: peer_id.clone(),
                        reason,
                        message: error.message.clone(),
                    });
                    eprintln!(
                        "[tape-replication] metadata sync failed for peer {}: {}",
                        peer_id.0, error.message
                    );
                }
            }

            let should_rerun = {
                let mut peer_state = self.inner.peer_state.lock().await;
                peer_state.dirty_again.remove(&peer_id)
            };

            if should_rerun && self.peer_is_available(&peer_id).await {
                eprintln!(
                    "[tape-replication] metadata sync rerunning peer={}: local operations arrived while sync was active",
                    peer_id.0
                );
                continue;
            }

            let mut peer_state = self.inner.peer_state.lock().await;
            peer_state.in_flight.remove(&peer_id);
            eprintln!("[tape-replication] metadata sync idle peer={}", peer_id.0);
            break;
        }
    }

    async fn sync_once(&self, peer: PairedPeer) -> Result<SyncSummary, ReplicationError> {
        let started_at = unix_time_ms();
        let local_clock_before = self.inner.catalog.current_clock().await?;
        let hello = self
            .inner
            .connection
            .hello(
                peer.clone(),
                HelloRequest {
                    device_id: self.inner.catalog.device_id().clone(),
                    node_id: self.inner.catalog.node_id().clone(),
                    current_clock: local_clock_before.clone(),
                },
                ConnectionPurpose::MetadataSync,
            )
            .await;

        let hello = match hello {
            Ok(hello) => hello,
            Err(error) => {
                self.write_replication_error(
                    &peer.node_id,
                    VersionVector::default(),
                    local_clock_before,
                    started_at,
                    error.message.clone(),
                )
                .await?;
                return Err(error);
            }
        };

        let sync_result = async {
            let outbound_operations = self
                .inner
                .catalog
                .all_operations()
                .await?
                .into_iter()
                .filter(|operation| !hello.current_clock.contains(&operation.id))
                .collect::<Vec<_>>();

            let push_ack = self
                .inner
                .connection
                .push_operations(
                    peer.clone(),
                    PushOperations {
                        sender_device_id: self.inner.catalog.device_id().clone(),
                        sender_node_id: self.inner.catalog.node_id().clone(),
                        sender_clock: local_clock_before.clone(),
                        operations: outbound_operations.clone(),
                    },
                )
                .await?;

            let local_clock_before_pull = self.inner.catalog.current_clock().await?;
            let pull_response = self
                .inner
                .connection
                .pull_operations(
                    peer.clone(),
                    PullOperations {
                        sender_device_id: self.inner.catalog.device_id().clone(),
                        sender_node_id: self.inner.catalog.node_id().clone(),
                        sender_clock: local_clock_before_pull.clone(),
                        known_clock: local_clock_before_pull,
                    },
                )
                .await?;

            let mut pulled_operations = 0;
            for operation in pull_response.operations {
                match self.inner.catalog.apply_remote_operation(operation).await? {
                    tape_catalog::ApplyOutcome::Applied => pulled_operations += 1,
                    tape_catalog::ApplyOutcome::Duplicate => {}
                }
            }

            Ok::<_, ReplicationError>(SyncSummary {
                peer_node_id: hello.node_id.clone(),
                peer_device_id: hello.device_id.clone(),
                pushed_operations: outbound_operations.len(),
                accepted_operations: push_ack.accepted.len(),
                pulled_operations,
                remote_clock: pull_response.remote_clock,
            })
        }
        .await;

        match sync_result {
            Ok(summary) => {
                self.inner
                    .catalog
                    .write_replication_state(&PeerReplicationState {
                        peer_node_id: summary.peer_node_id.clone(),
                        last_known_remote_clock: summary.remote_clock.clone(),
                        last_sent_clock: local_clock_before,
                        last_sync_started_at_unix_ms: Some(started_at),
                        last_sync_finished_at_unix_ms: Some(unix_time_ms()),
                        last_error: None,
                    })
                    .await?;
                Ok(summary)
            }
            Err(error) => {
                self.write_replication_error(
                    &hello.node_id,
                    hello.current_clock,
                    local_clock_before,
                    started_at,
                    error.message.clone(),
                )
                .await?;
                Err(error)
            }
        }
    }

    async fn write_replication_error(
        &self,
        peer_node_id: &NodeId,
        remote_clock: VersionVector,
        last_sent_clock: VersionVector,
        started_at: i64,
        message: String,
    ) -> Result<(), ReplicationError> {
        self.inner
            .catalog
            .write_replication_state(&PeerReplicationState {
                peer_node_id: peer_node_id.clone(),
                last_known_remote_clock: remote_clock,
                last_sent_clock,
                last_sync_started_at_unix_ms: Some(started_at),
                last_sync_finished_at_unix_ms: Some(unix_time_ms()),
                last_error: Some(message),
            })
            .await
            .map_err(ReplicationError::from)
    }

    async fn peer_is_available(&self, peer_id: &PeerId) -> bool {
        self.inner
            .connection
            .status(peer_id.clone())
            .await
            .is_some_and(|snapshot| snapshot.state == PeerConnectionState::Available)
    }

    async fn known_paired_peers(&self) -> Result<Vec<PairedPeer>, ReplicationError> {
        Ok(self
            .inner
            .catalog
            .known_peers()
            .await?
            .into_iter()
            .filter_map(paired_peer_from_known_peer)
            .collect())
    }
}

impl MetadataSyncService for RustMetadataSyncService {
    fn subscribe(&self) -> broadcast::Receiver<MetadataSyncEvent> {
        self.inner.events.subscribe()
    }

    fn start<'a>(&'a self) -> MetadataSyncFuture<'a, Result<(), ReplicationError>> {
        Box::pin(async move {
            self.start_inner();
            Ok(())
        })
    }

    fn request_sync_all_available<'a>(
        &'a self,
        reason: MetadataSyncReason,
    ) -> MetadataSyncFuture<'a, Result<(), ReplicationError>> {
        Box::pin(async move { self.request_sync_all_available_inner(reason).await })
    }
}

fn paired_peer_from_known_peer(peer: KnownPeer) -> Option<PairedPeer> {
    let replication_address = parse_socket_addr(peer.last_replication_address.as_deref())?;
    let pairing_address =
        parse_socket_addr(peer.last_pairing_address.as_deref()).unwrap_or(replication_address);

    Some(PairedPeer {
        node_id: peer.node_id,
        device_id: peer.device_id,
        device_name: peer.last_device_name,
        pairing_address,
        replication_address,
        library: None,
    })
}

fn parse_socket_addr(value: Option<&str>) -> Option<SocketAddr> {
    value.and_then(|value| value.parse::<SocketAddr>().ok())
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

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    use crate::{
        BlobPayload, MdnsDiscoveryConfig, PeerHello, ProgressSink, PullOperationsResponse,
        PushOperationsAck, ReplicationFuture, ReplicationManager, ReplicationManagerConfig,
    };
    use tape_catalog::{AddTag, CatalogConfig, KnownPeer};
    use tape_core::{ConnectionEvent, DeviceId, PeerConnectionSnapshot, TagId};
    use tempfile::tempdir;

    use super::*;
    struct CountingConnection {
        manager: Arc<ReplicationManager>,
        state: PeerConnectionState,
        hello_calls: AtomicUsize,
        last_push_operation_count: AtomicUsize,
        active_syncs: AtomicUsize,
        max_active_syncs: AtomicUsize,
        delay: Duration,
    }

    impl CountingConnection {
        fn available(delay: Duration) -> Arc<Self> {
            Arc::new(Self::new(PeerConnectionState::Available, delay))
        }

        fn offline() -> Arc<Self> {
            Arc::new(Self::new(PeerConnectionState::Offline, Duration::ZERO))
        }

        fn new(state: PeerConnectionState, delay: Duration) -> Self {
            Self {
                manager: Arc::new(
                    ReplicationManager::with_config(ReplicationManagerConfig {
                        local_node_id: "test-node".into(),
                        device_id: DeviceId::from("test-device"),
                        device_name: "Test Device".to_owned(),
                        mdns: MdnsDiscoveryConfig {
                            enabled: false,
                            ..Default::default()
                        },
                    })
                    .unwrap(),
                ),
                state,
                hello_calls: AtomicUsize::new(0),
                last_push_operation_count: AtomicUsize::new(0),
                active_syncs: AtomicUsize::new(0),
                max_active_syncs: AtomicUsize::new(0),
                delay,
            }
        }

        fn observe_active_sync(&self) {
            let active = self.active_syncs.fetch_add(1, Ordering::SeqCst) + 1;
            loop {
                let max = self.max_active_syncs.load(Ordering::SeqCst);
                if active <= max
                    || self
                        .max_active_syncs
                        .compare_exchange(max, active, Ordering::SeqCst, Ordering::SeqCst)
                        .is_ok()
                {
                    break;
                }
            }
        }
    }

    impl ConnectionService for CountingConnection {
        fn subscribe(&self) -> broadcast::Receiver<ConnectionEvent> {
            let (_tx, rx) = broadcast::channel(1);
            rx
        }

        fn status<'a>(
            &'a self,
            peer_id: PeerId,
        ) -> ReplicationFuture<'a, Option<PeerConnectionSnapshot>> {
            Box::pin(async move {
                Some(PeerConnectionSnapshot {
                    peer_id,
                    node_id: "peer-node".into(),
                    device_name: "Peer".to_owned(),
                    state: self.state,
                    last_checked_at_unix_ms: Some(unix_time_ms()),
                    last_success_at_unix_ms: if self.state == PeerConnectionState::Available {
                        Some(unix_time_ms())
                    } else {
                        None
                    },
                    last_error: None,
                })
            })
        }

        fn register_peer<'a>(
            &'a self,
            _peer: PairedPeer,
        ) -> ReplicationFuture<'a, Result<(), ReplicationError>> {
            Box::pin(async move { Ok(()) })
        }

        fn unregister_peer<'a>(
            &'a self,
            _peer_id: PeerId,
        ) -> ReplicationFuture<'a, Result<(), ReplicationError>> {
            Box::pin(async move { Ok(()) })
        }

        fn probe<'a>(
            &'a self,
            peer: PairedPeer,
        ) -> ReplicationFuture<'a, Result<PeerConnectionSnapshot, ReplicationError>> {
            Box::pin(async move {
                Ok(PeerConnectionSnapshot {
                    peer_id: peer_id_for(&peer),
                    node_id: peer.node_id,
                    device_name: peer.device_name,
                    state: self.state,
                    last_checked_at_unix_ms: Some(unix_time_ms()),
                    last_success_at_unix_ms: None,
                    last_error: None,
                })
            })
        }

        fn hello<'a>(
            &'a self,
            _peer: PairedPeer,
            _request: HelloRequest,
            _purpose: ConnectionPurpose,
        ) -> ReplicationFuture<'a, Result<PeerHello, ReplicationError>> {
            Box::pin(async move {
                self.hello_calls.fetch_add(1, Ordering::SeqCst);
                self.observe_active_sync();
                if !self.delay.is_zero() {
                    tokio::time::sleep(self.delay).await;
                }
                Ok(PeerHello {
                    device_id: DeviceId::from("peer-device"),
                    node_id: "peer-node".into(),
                    current_clock: VersionVector::default(),
                })
            })
        }

        fn push_operations<'a>(
            &'a self,
            _peer: PairedPeer,
            request: PushOperations,
        ) -> ReplicationFuture<'a, Result<PushOperationsAck, ReplicationError>> {
            Box::pin(async move {
                self.last_push_operation_count
                    .store(request.operations.len(), Ordering::SeqCst);
                Ok(PushOperationsAck {
                    accepted: request
                        .operations
                        .into_iter()
                        .map(|operation| operation.id)
                        .collect(),
                    remote_clock: VersionVector::default(),
                })
            })
        }

        fn pull_operations<'a>(
            &'a self,
            _peer: PairedPeer,
            _request: PullOperations,
        ) -> ReplicationFuture<'a, Result<PullOperationsResponse, ReplicationError>> {
            Box::pin(async move {
                self.active_syncs.fetch_sub(1, Ordering::SeqCst);
                Ok(PullOperationsResponse {
                    operations: Vec::new(),
                    remote_clock: VersionVector::default(),
                })
            })
        }

        fn fetch_database<'a>(
            &'a self,
            _peer: PairedPeer,
            _destination: PathBuf,
            _size_bytes: u64,
            _progress: ProgressSink,
        ) -> ReplicationFuture<'a, Result<u64, ReplicationError>> {
            Box::pin(async move { Err(ReplicationError::new("not implemented")) })
        }

        fn fetch_blob<'a>(
            &'a self,
            _peer: PairedPeer,
            _blob_id: tape_core::BlobId,
            _size_bytes: u64,
            _blob_root: PathBuf,
            _progress: ProgressSink,
        ) -> ReplicationFuture<'a, Result<BlobPayload, ReplicationError>> {
            Box::pin(async move { Err(ReplicationError::new("not implemented")) })
        }

        fn fetch_track_artwork<'a>(
            &'a self,
            _peer: PairedPeer,
            _track_id: tape_core::TrackId,
            _size_bytes: u64,
            _blob_root: PathBuf,
            _progress: ProgressSink,
        ) -> ReplicationFuture<'a, Result<BlobPayload, ReplicationError>> {
            Box::pin(async move { Err(ReplicationError::new("not implemented")) })
        }

        fn replication_manager(&self) -> Arc<ReplicationManager> {
            self.manager.clone()
        }
    }

    async fn test_catalog() -> Arc<Catalog> {
        let dir = tempdir().unwrap();
        let catalog = Catalog::open(CatalogConfig {
            db_path: dir.path().join("catalog.db"),
            device_id: DeviceId::from("test-device"),
            node_id: "test-node".into(),
            device_name: "Test Device".to_owned(),
            library_name: "Test Library".to_owned(),
        })
        .await
        .unwrap();
        std::mem::forget(dir);
        let catalog = Arc::new(catalog);
        catalog
            .upsert_known_peer(&KnownPeer {
                node_id: "peer-node".into(),
                device_id: DeviceId::from("peer-device"),
                last_device_name: "Peer".to_owned(),
                last_replication_address: Some("[::1]:45555".to_owned()),
                last_pairing_address: Some("[::1]:45556".to_owned()),
                last_seen_at_ms: None,
                last_reachable_at_ms: None,
                last_error: None,
            })
            .await
            .unwrap();
        catalog
    }

    #[tokio::test]
    async fn local_operation_debounce_coalesces_sync_wakeups() {
        let catalog = test_catalog().await;
        let connection = CountingConnection::available(Duration::ZERO);
        let engine = RustMetadataSyncService::new(catalog.clone(), connection.clone());
        engine.start().await.unwrap();

        catalog
            .add_tag(AddTag {
                tag_id: TagId::from("tag-one"),
                name: "one".to_owned(),
            })
            .await
            .unwrap();
        catalog
            .add_tag(AddTag {
                tag_id: TagId::from("tag-two"),
                name: "two".to_owned(),
            })
            .await
            .unwrap();

        wait_until(Duration::from_secs(3), || {
            connection.hello_calls.load(Ordering::SeqCst) >= 1
        })
        .await;

        assert_eq!(connection.hello_calls.load(Ordering::SeqCst), 1);
        assert_eq!(
            connection.last_push_operation_count.load(Ordering::SeqCst),
            2
        );
    }

    #[tokio::test]
    async fn local_operation_sync_wakeup_ignores_offline_peers() {
        let catalog = test_catalog().await;
        let connection = CountingConnection::offline();
        let engine = RustMetadataSyncService::new(catalog.clone(), connection.clone());
        engine.start().await.unwrap();

        catalog
            .add_tag(AddTag {
                tag_id: TagId::from("tag-offline"),
                name: "offline".to_owned(),
            })
            .await
            .unwrap();
        tokio::time::sleep(Duration::from_millis(1_300)).await;

        assert_eq!(connection.hello_calls.load(Ordering::SeqCst), 0);
    }

    #[tokio::test]
    async fn repeated_sync_requests_for_peer_do_not_overlap() {
        let catalog = test_catalog().await;
        let connection = CountingConnection::available(Duration::from_millis(100));
        let engine = RustMetadataSyncService::new(catalog, connection.clone());
        engine
            .request_sync_all_available(MetadataSyncReason::Manual)
            .await
            .unwrap();
        engine
            .request_sync_all_available(MetadataSyncReason::Manual)
            .await
            .unwrap();

        wait_until(Duration::from_secs(3), || {
            connection.hello_calls.load(Ordering::SeqCst) >= 2
        })
        .await;

        assert_eq!(connection.max_active_syncs.load(Ordering::SeqCst), 1);
    }

    async fn wait_until(timeout: Duration, condition: impl Fn() -> bool) {
        let deadline = tokio::time::Instant::now() + timeout;
        while tokio::time::Instant::now() < deadline {
            if condition() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert!(condition());
    }
}

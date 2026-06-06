use std::io::ErrorKind;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use tape_catalog::{BlobCacheStatus, Catalog};
use tape_core::{BlobId, DeviceId, NodeId, TrackId, VersionVector};
use tape_protocol::{FetchBlob, FetchTrackArtwork, HelloRequest};
use tokio::sync::Mutex;
use tokio::task::JoinHandle;

use crate::discovery::pairing::{self, PairingIdentity};
use crate::discovery::{MdnsAdvertisement, MdnsDiscovery, MdnsDiscoveryConfig, PairingServer};
use crate::{
    AdvertisedLibrary, BlobDownloadSummary, DiscoveredPeer, Discovery, PairedPeer, PairingCode,
    PairingSession, ReplicationError, ReplicationTransport, Replicator, SyncSummary,
    TcpJsonTransport, catalog_error, serve_tcp_listener, write_downloaded_blob,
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

pub struct ReplicationManager {
    inner: Arc<ReplicationManagerInner>,
}

struct ReplicationManagerInner {
    local_node_id: NodeId,
    device_id: DeviceId,
    device_name: String,
    mdns: MdnsDiscovery,
    replication_server: Mutex<Option<ReplicationServerState>>,
    pairing: Mutex<Option<ActivePairing>>,
    advertised_library: Mutex<Option<AdvertisedLibrary>>,
}

struct ReplicationServerState {
    port: u16,
    catalog: Arc<Catalog>,
    _advertisement: MdnsAdvertisement,
}

struct ActivePairing {
    _server: PairingServer,
    _advertisement: MdnsAdvertisement,
}

pub struct ReplicationServerHandle {
    pub address: SocketAddr,
    pub port: u16,
    tasks: Vec<JoinHandle<()>>,
}

impl Drop for ReplicationServerHandle {
    fn drop(&mut self) {
        for task in &self.tasks {
            task.abort();
        }
    }
}

impl Clone for ReplicationManager {
    fn clone(&self) -> Self {
        Self {
            inner: self.inner.clone(),
        }
    }
}

impl Default for ReplicationManager {
    fn default() -> Self {
        Self::new()
    }
}

impl ReplicationManager {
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
                local_node_id: config.local_node_id,
                device_id: config.device_id,
                device_name: config.device_name,
                mdns: MdnsDiscovery::new(config.mdns)?,
                replication_server: Mutex::new(None),
                pairing: Mutex::new(None),
                advertised_library: Mutex::new(None),
            }),
        })
    }

    pub async fn discover_peers(&self) -> Result<Discovery, ReplicationError> {
        self.inner.mdns.browse(self.inner.local_node_id.clone())
    }

    pub async fn start_replication_server(
        &self,
        catalog: Arc<Catalog>,
    ) -> Result<ReplicationServerHandle, ReplicationError> {
        if !self.inner.mdns.is_enabled() {
            *self.inner.replication_server.lock().await = Some(ReplicationServerState {
                port: 0,
                catalog: catalog.clone(),
                _advertisement: self.inner.mdns.advertise_replication(
                    &PairingIdentity {
                        node_id: self.inner.local_node_id.clone(),
                        device_id: self.inner.device_id.clone(),
                        device_name: self.inner.device_name.clone(),
                        replication_port: 0,
                        library: self
                            .advertised_library_for_catalog(catalog.as_ref())
                            .await?,
                    },
                    0,
                )?,
            });
            return Ok(ReplicationServerHandle {
                address: SocketAddr::from((Ipv4Addr::LOCALHOST, 0)),
                port: 0,
                tasks: Vec::new(),
            });
        }

        let bound = bind_replication_listeners().await?;
        let tasks = bound
            .listeners
            .into_iter()
            .map(|listener| {
                let catalog = catalog.clone();
                let node_id = self.inner.local_node_id.clone();
                tokio::spawn(async move {
                    if let Err(error) = serve_tcp_listener(listener, catalog, node_id).await {
                        eprintln!("[tape-replication] replication server stopped: {error}");
                    }
                })
            })
            .collect::<Vec<_>>();

        eprintln!(
            "[tape-replication] replication server listening on port {} (ipv4={}, ipv6={})",
            bound.port, bound.ipv4, bound.ipv6
        );

        let library = self
            .advertised_library_for_catalog(catalog.as_ref())
            .await?;
        let identity = PairingIdentity {
            node_id: self.inner.local_node_id.clone(),
            device_id: self.inner.device_id.clone(),
            device_name: self.inner.device_name.clone(),
            replication_port: bound.port,
            library,
        };
        let advertisement = self
            .inner
            .mdns
            .advertise_replication(&identity, bound.port)?;

        *self.inner.replication_server.lock().await = Some(ReplicationServerState {
            port: bound.port,
            catalog,
            _advertisement: advertisement,
        });

        Ok(ReplicationServerHandle {
            address: bound.loopback_address,
            port: bound.port,
            tasks,
        })
    }

    pub async fn start_pairing_server(&self) -> Result<PairingSession, ReplicationError> {
        self.stop_pairing_server().await;
        let catalog = self
            .inner
            .replication_server
            .lock()
            .await
            .as_ref()
            .map(|server| server.catalog.clone())
            .ok_or_else(|| {
                ReplicationError::new(
                    "replication server must be started before pairing can be advertised",
                )
            })?;
        self.advertised_library_for_catalog(catalog.as_ref())
            .await?;
        let identity = self.pairing_identity().await?;
        let server = PairingServer::start(identity.clone()).await?;
        let advertisement = self
            .inner
            .mdns
            .advertise_pairing(&identity, server.address.port())?;
        let session = server.session.clone();
        *self.inner.pairing.lock().await = Some(ActivePairing {
            _server: server,
            _advertisement: advertisement,
        });
        Ok(session)
    }

    pub async fn stop_pairing_server(&self) {
        let previous = self.inner.pairing.lock().await.take();
        if previous.is_some() {
            eprintln!("[tape-replication] stopped pairing service");
        }
    }

    pub async fn submit_pairing_code(
        &self,
        peer: DiscoveredPeer,
        code: PairingCode,
    ) -> Result<PairedPeer, ReplicationError> {
        pairing::submit_pairing_code(peer, code, self.client_pairing_identity()).await
    }

    pub async fn probe_peer(
        &self,
        peer: &PairedPeer,
    ) -> Result<PeerReachability, ReplicationError> {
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
                Ok::<PeerReachability, ReplicationError>(PeerReachability::Available)
            } else {
                Ok::<PeerReachability, ReplicationError>(PeerReachability::Offline)
            }
        };

        match tokio::time::timeout(Duration::from_secs(2), probe).await {
            Ok(Ok(reachability)) => Ok(reachability),
            Ok(Err(_)) | Err(_) => Ok(PeerReachability::Offline),
        }
    }

    pub async fn sync_metadata(
        &self,
        catalog: &Catalog,
        peer: &PairedPeer,
    ) -> Result<SyncSummary, ReplicationError> {
        eprintln!(
            "[tape-replication] metadata sync starting with peer {} at {}",
            peer.node_id.0, peer.replication_address
        );
        let transport = TcpJsonTransport::connect(peer.replication_address)
            .await
            .map_err(|error| {
                ReplicationError::new(format!(
                    "metadata sync connect to {} failed: {}",
                    peer.replication_address, error.message
                ))
            })?;
        let mut replicator = Replicator::new(self.inner.local_node_id.clone(), transport);
        let summary = replicator.sync_once(catalog).await?;
        eprintln!(
            "[tape-replication] metadata sync succeeded with peer {} pushed={} accepted={} pulled={}",
            summary.peer_node_id.0,
            summary.pushed_operations,
            summary.accepted_operations,
            summary.pulled_operations
        );
        Ok(summary)
    }

    pub async fn fetch_database(
        &self,
        peer: &PairedPeer,
        destination: &std::path::Path,
        on_progress: impl Fn(u64, u64),
    ) -> Result<u64, ReplicationError> {
        eprintln!(
            "[tape-replication] fetching database from peer {} at {}",
            peer.node_id.0, peer.replication_address
        );
        let size_bytes = peer
            .library
            .as_ref()
            .map(|library| library.database_size_bytes)
            .ok_or_else(|| {
                ReplicationError::new(format!(
                    "peer {} did not advertise a database size",
                    peer.node_id.0
                ))
            })?;
        let mut transport = TcpJsonTransport::connect(peer.replication_address).await?;
        transport
            .fetch_database(destination, size_bytes, on_progress)
            .await
    }

    pub async fn download_blobs(
        &self,
        catalog: &Catalog,
        peer: &PairedPeer,
        blob_ids: Vec<BlobId>,
        blob_root: &Path,
    ) -> Result<BlobDownloadSummary, ReplicationError> {
        eprintln!(
            "[tape-replication] blob download starting with peer {} at {} blobs={}",
            peer.node_id.0,
            peer.replication_address,
            blob_ids.len()
        );

        std::fs::create_dir_all(blob_root).map_err(|error| {
            ReplicationError::new(format!("failed to create blob directory: {error}"))
        })?;

        let mut transport = TcpJsonTransport::connect(peer.replication_address)
            .await
            .map_err(|error| {
                ReplicationError::new(format!(
                    "blob download connect to {} failed: {}",
                    peer.replication_address, error.message
                ))
            })?;

        let mut downloaded_tracks = 0;
        let mut already_present_tracks = 0;
        let mut missing_remote_blobs = 0;

        for blob_id in &blob_ids {
            if catalog
                .blob_entry(blob_id)
                .await
                .map_err(catalog_error)?
                .is_some_and(|entry| {
                    entry.status == BlobCacheStatus::Present
                        && entry.local_path.as_ref().is_some_and(|path| path.exists())
                })
            {
                already_present_tracks += 1;
                continue;
            }

            let size_bytes = catalog
                .blob_metadata(blob_id)
                .await
                .map_err(catalog_error)?
                .ok_or_else(|| {
                    ReplicationError::new(format!("blob {} has no size metadata", blob_id.0))
                })?
                .size_bytes;
            match transport
                .fetch_blob(FetchBlob {
                    blob_id: blob_id.clone(),
                    size_bytes,
                })
                .await
            {
                Ok(payload) => {
                    write_downloaded_blob(catalog, &payload, blob_root).await?;
                    downloaded_tracks += 1;
                }
                Err(error)
                    if error.message.contains("unknown blob")
                        || error.message.contains("not available locally")
                        || error.message.contains("has no local path") =>
                {
                    missing_remote_blobs += 1;
                }
                Err(error) => return Err(error),
            }
        }

        eprintln!(
            "[tape-replication] blob download finished with peer {} downloaded={} already_present={} missing={}",
            peer.node_id.0, downloaded_tracks, already_present_tracks, missing_remote_blobs
        );

        Ok(BlobDownloadSummary {
            tag_id: None,
            requested_tracks: blob_ids.len(),
            downloaded_tracks,
            already_present_tracks,
            missing_remote_blobs,
        })
    }

    pub async fn download_track_artwork(
        &self,
        catalog: &Catalog,
        peer: &PairedPeer,
        track_ids: Vec<TrackId>,
        blob_root: &Path,
    ) -> Result<BlobDownloadSummary, ReplicationError> {
        eprintln!(
            "[tape-replication] track artwork download starting with peer {} at {} tracks={}",
            peer.node_id.0,
            peer.replication_address,
            track_ids.len()
        );

        std::fs::create_dir_all(blob_root).map_err(|error| {
            ReplicationError::new(format!("failed to create blob directory: {error}"))
        })?;

        let mut transport = TcpJsonTransport::connect(peer.replication_address)
            .await
            .map_err(|error| {
                ReplicationError::new(format!(
                    "track artwork download connect to {} failed: {}",
                    peer.replication_address, error.message
                ))
            })?;

        let mut downloaded_tracks = 0;
        let mut already_present_tracks = 0;
        let mut missing_remote_blobs = 0;

        for track_id in &track_ids {
            let Some(track) = catalog.track(track_id).await.map_err(catalog_error)? else {
                missing_remote_blobs += 1;
                continue;
            };
            let (Some(blob_id), Some(size_bytes)) =
                (track.cover_art.as_ref(), track.cover_art_size_bytes)
            else {
                missing_remote_blobs += 1;
                continue;
            };
            if catalog
                .blob_entry(blob_id)
                .await
                .map_err(catalog_error)?
                .is_some_and(|entry| {
                    entry.status == BlobCacheStatus::Present
                        && entry.local_path.as_ref().is_some_and(|path| path.exists())
                })
            {
                already_present_tracks += 1;
                continue;
            }

            match transport
                .fetch_track_artwork(FetchTrackArtwork {
                    track_id: track_id.clone(),
                    size_bytes,
                })
                .await
            {
                Ok(payload) => {
                    write_downloaded_blob(catalog, &payload, blob_root).await?;
                    catalog
                        .set_cover_art(
                            track_id.clone(),
                            payload.blob_id.clone(),
                            payload.size_bytes,
                        )
                        .await
                        .map_err(catalog_error)?;
                    downloaded_tracks += 1;
                }
                Err(error)
                    if error.message.contains("unknown track")
                        || error.message.contains("has no artwork blob")
                        || error.message.contains("unknown blob")
                        || error.message.contains("not available locally")
                        || error.message.contains("has no local path")
                        || error
                            .message
                            .contains("has no local audio file to extract artwork from")
                        || error.message.contains("failed to read artwork metadata")
                        || error.message.contains("has no metadata tag")
                        || error.message.contains("has no embedded artwork")
                        || error.message.contains("has no embedded or sidecar artwork")
                        || error.message.contains("failed to read sidecar artwork") =>
                {
                    missing_remote_blobs += 1;
                }
                Err(error) => return Err(error),
            }
        }

        eprintln!(
            "[tape-replication] track artwork download finished with peer {} downloaded={} already_present={} missing={}",
            peer.node_id.0, downloaded_tracks, already_present_tracks, missing_remote_blobs
        );

        Ok(BlobDownloadSummary {
            tag_id: None,
            requested_tracks: track_ids.len(),
            downloaded_tracks,
            already_present_tracks,
            missing_remote_blobs,
        })
    }

    pub async fn download_tracks(
        &self,
        catalog: &Catalog,
        peer: &PairedPeer,
        tracks: Vec<TrackId>,
        blob_root: &Path,
    ) -> Result<BlobDownloadSummary, ReplicationError> {
        eprintln!(
            "[tape-replication] track download starting with peer {} at {} tracks={}",
            peer.node_id.0,
            peer.replication_address,
            tracks.len()
        );

        let transport = TcpJsonTransport::connect(peer.replication_address)
            .await
            .map_err(|error| {
                ReplicationError::new(format!(
                    "track download connect to {} failed: {}",
                    peer.replication_address, error.message
                ))
            })?;
        let mut replicator = Replicator::new(self.inner.local_node_id.clone(), transport);
        let summary = replicator
            .download_tracks(catalog, &tracks, blob_root)
            .await?;

        eprintln!(
            "[tape-replication] track download finished with peer {} downloaded={} already_present={} missing={}",
            peer.node_id.0,
            summary.downloaded_tracks,
            summary.already_present_tracks,
            summary.missing_remote_blobs
        );

        Ok(summary)
    }

    async fn pairing_identity(&self) -> Result<PairingIdentity, ReplicationError> {
        let replication_port = self
            .inner
            .replication_server
            .lock()
            .await
            .as_ref()
            .map(|server| server.port)
            .ok_or_else(|| {
                ReplicationError::new(
                    "replication server must be started before pairing can be advertised",
                )
            })?;

        Ok(PairingIdentity {
            node_id: self.inner.local_node_id.clone(),
            device_id: self.inner.device_id.clone(),
            device_name: self.inner.device_name.clone(),
            replication_port,
            library: self.inner.advertised_library.lock().await.clone(),
        })
    }

    fn client_pairing_identity(&self) -> PairingIdentity {
        PairingIdentity {
            node_id: self.inner.local_node_id.clone(),
            device_id: self.inner.device_id.clone(),
            device_name: self.inner.device_name.clone(),
            replication_port: 0,
            library: None,
        }
    }

    async fn advertised_library_for_catalog(
        &self,
        catalog: &Catalog,
    ) -> Result<Option<AdvertisedLibrary>, ReplicationError> {
        let library_info = catalog.library_info().await.map_err(catalog_error)?;
        let database_size_bytes = catalog.database_size_bytes().await.map_err(catalog_error)?;
        let advertised = AdvertisedLibrary {
            library_id: library_info.library_id,
            name: library_info.library_name,
            origin_node_id: library_info.main_node_id,
            created_at_unix_ms: Some(library_info.created_at_ms),
            database_size_bytes,
        };
        *self.inner.advertised_library.lock().await = Some(advertised.clone());
        Ok(Some(advertised))
    }
}

struct BoundReplicationListeners {
    listeners: Vec<tokio::net::TcpListener>,
    port: u16,
    ipv4: bool,
    ipv6: bool,
    loopback_address: SocketAddr,
}

async fn bind_replication_listeners() -> Result<BoundReplicationListeners, ReplicationError> {
    let mut listeners = Vec::new();
    let mut ipv4 = false;
    let mut ipv6 = false;

    match tokio::net::TcpListener::bind(SocketAddr::from((Ipv6Addr::UNSPECIFIED, 0))).await {
        Ok(listener) => {
            let port = listener
                .local_addr()
                .map_err(|error| ReplicationError::new(format!("replication io error: {error}")))?
                .port();
            listeners.push(listener);
            ipv6 = true;

            match tokio::net::TcpListener::bind(SocketAddr::from((Ipv4Addr::UNSPECIFIED, port)))
                .await
            {
                Ok(listener) => {
                    listeners.push(listener);
                    ipv4 = true;
                }
                Err(error) if error.kind() == ErrorKind::AddrInUse => {
                    ipv4 = true;
                }
                Err(error) => {
                    eprintln!(
                        "[tape-replication] replication IPv4 listener unavailable on port {port}: {error}"
                    );
                }
            }

            return Ok(BoundReplicationListeners {
                listeners,
                port,
                ipv4,
                ipv6,
                loopback_address: SocketAddr::new(IpAddr::V6(Ipv6Addr::LOCALHOST), port),
            });
        }
        Err(error) => {
            eprintln!("[tape-replication] replication IPv6 listener unavailable: {error}");
        }
    }

    let listener = tokio::net::TcpListener::bind(SocketAddr::from((Ipv4Addr::UNSPECIFIED, 0)))
        .await
        .map_err(|error| ReplicationError::new(format!("replication io error: {error}")))?;
    let port = listener
        .local_addr()
        .map_err(|error| ReplicationError::new(format!("replication io error: {error}")))?
        .port();
    listeners.push(listener);
    ipv4 = true;

    Ok(BoundReplicationListeners {
        listeners,
        port,
        ipv4,
        ipv6,
        loopback_address: SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), port),
    })
}

#![allow(async_fn_in_trait)]

mod connection;
mod discovery;
mod manager;
mod metadata_sync;

use std::fmt;
use std::path::Path;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use lofty::picture::PictureType;
use lofty::prelude::TaggedFileExt;
use lofty::read_from_path;

use base64::Engine;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::tcp::{OwnedReadHalf, OwnedWriteHalf};
use tokio::net::{TcpListener, TcpStream};

use tape_catalog::{ApplyOutcome, BlobCacheEntry, BlobCacheStatus, Catalog, PeerReplicationState};
use tape_core::{BlobId, NodeId, OpId, TagId, TrackId, TrackSource, VersionVector};
pub use tape_protocol::{
    BlobPayload, ControlRequest, ControlResponse, FetchBlob, FetchDatabase, FetchTrackArtwork,
    HelloRequest, PeerHello, PullOperations, PullOperationsResponse, PushOperations,
    PushOperationsAck,
};
use tape_protocol::{ReplicationRequest, ReplicationResponse};

pub use connection::{
    BroadcastResponse, ConnectionFuture, ConnectionService, ConnectionSnapshot, PeerWatch,
    RustConnectionService,
};
pub use discovery::{
    AdvertisedLibrary, DiscoveredPeer, DiscoveredPeerService, Discovery, DiscoveryEvent,
    MdnsDiscoveryConfig, PairedPeer, PairingCode, PairingIdentity, PairingServer, PairingSession,
};
pub use manager::{
    PeerReachability, ReplicationManager, ReplicationManagerConfig, ReplicationServerHandle,
};
pub use metadata_sync::{
    MetadataSyncEvent, MetadataSyncFuture, MetadataSyncReason, MetadataSyncService,
    RustMetadataSyncService,
};

pub type ReplicationFuture<'a, T> = ConnectionFuture<'a, T>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReplicationError {
    pub message: String,
}

impl ReplicationError {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

impl fmt::Display for ReplicationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for ReplicationError {}

impl From<tape_catalog::CatalogError> for ReplicationError {
    fn from(error: tape_catalog::CatalogError) -> Self {
        catalog_error(error)
    }
}

pub trait ReplicationTransport {
    async fn hello(&mut self, request: HelloRequest) -> Result<PeerHello, ReplicationError>;
    async fn push_operations(
        &mut self,
        request: PushOperations,
    ) -> Result<PushOperationsAck, ReplicationError>;
    async fn pull_operations(
        &mut self,
        request: PullOperations,
    ) -> Result<PullOperationsResponse, ReplicationError>;
    async fn fetch_blob(&mut self, request: FetchBlob) -> Result<BlobPayload, ReplicationError>;
    async fn fetch_track_artwork(
        &mut self,
        request: FetchTrackArtwork,
    ) -> Result<BlobPayload, ReplicationError>;
}

pub trait ReplicationService: Send + Sync {
    fn discover_peers<'a>(&'a self) -> ReplicationFuture<'a, Result<Discovery, ReplicationError>>;

    fn start_pairing_server<'a>(
        &'a self,
    ) -> ReplicationFuture<'a, Result<PairingSession, ReplicationError>>;

    fn stop_pairing_server<'a>(&'a self) -> ReplicationFuture<'a, ()>;

    fn submit_pairing_code<'a>(
        &'a self,
        peer: DiscoveredPeer,
        code: PairingCode,
    ) -> ReplicationFuture<'a, Result<PairedPeer, ReplicationError>>;
}

impl ReplicationService for ReplicationManager {
    fn discover_peers<'a>(&'a self) -> ReplicationFuture<'a, Result<Discovery, ReplicationError>> {
        Box::pin(async move { ReplicationManager::discover_peers(self).await })
    }

    fn start_pairing_server<'a>(
        &'a self,
    ) -> ReplicationFuture<'a, Result<PairingSession, ReplicationError>> {
        Box::pin(async move { ReplicationManager::start_pairing_server(self).await })
    }

    fn stop_pairing_server<'a>(&'a self) -> ReplicationFuture<'a, ()> {
        Box::pin(async move { ReplicationManager::stop_pairing_server(self).await })
    }

    fn submit_pairing_code<'a>(
        &'a self,
        peer: DiscoveredPeer,
        code: PairingCode,
    ) -> ReplicationFuture<'a, Result<PairedPeer, ReplicationError>> {
        Box::pin(async move { ReplicationManager::submit_pairing_code(self, peer, code).await })
    }
}

pub struct Replicator<T> {
    local_node_id: NodeId,
    transport: T,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyncSummary {
    pub peer_node_id: NodeId,
    pub peer_device_id: tape_core::DeviceId,
    pub pushed_operations: usize,
    pub accepted_operations: usize,
    pub pulled_operations: usize,
    pub remote_clock: VersionVector,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlobDownloadSummary {
    pub tag_id: Option<TagId>,
    pub requested_tracks: usize,
    pub downloaded_tracks: usize,
    pub already_present_tracks: usize,
    pub missing_remote_blobs: usize,
}

impl<T> Replicator<T>
where
    T: ReplicationTransport,
{
    pub fn new(local_node_id: impl Into<NodeId>, transport: T) -> Self {
        Self {
            local_node_id: local_node_id.into(),
            transport,
        }
    }

    pub async fn sync_once(&mut self, catalog: &Catalog) -> Result<SyncSummary, ReplicationError> {
        let started_at = unix_time_ms();
        let local_clock_before = catalog.current_clock().await.map_err(catalog_error)?;
        let hello = self
            .transport
            .hello(HelloRequest {
                device_id: catalog.device_id().clone(),
                node_id: self.local_node_id.clone(),
                current_clock: local_clock_before.clone(),
            })
            .await?;

        let sync_result = async {
            let outbound_operations = catalog
                .all_operations()
                .await
                .map_err(catalog_error)?
                .into_iter()
                .filter(|operation| !hello.current_clock.contains(&operation.id))
                .collect::<Vec<_>>();

            let push_ack = self
                .transport
                .push_operations(PushOperations {
                    sender_device_id: catalog.device_id().clone(),
                    sender_node_id: self.local_node_id.clone(),
                    sender_clock: local_clock_before.clone(),
                    operations: outbound_operations.clone(),
                })
                .await?;

            let local_clock_before_pull = catalog.current_clock().await.map_err(catalog_error)?;

            let pull_response = self
                .transport
                .pull_operations(PullOperations {
                    sender_device_id: catalog.device_id().clone(),
                    sender_node_id: self.local_node_id.clone(),
                    sender_clock: local_clock_before_pull.clone(),
                    known_clock: local_clock_before_pull.clone(),
                })
                .await?;

            let mut pulled_operations = 0;
            for operation in pull_response.operations {
                match catalog
                    .apply_remote_operation(operation)
                    .await
                    .map_err(catalog_error)?
                {
                    ApplyOutcome::Applied => pulled_operations += 1,
                    ApplyOutcome::Duplicate => {}
                }
            }

            Ok::<_, ReplicationError>(SyncSummary {
                peer_node_id: hello.node_id.clone(),
                peer_device_id: hello.device_id.clone(),
                pushed_operations: outbound_operations.len(),
                accepted_operations: push_ack.accepted.len(),
                pulled_operations,
                remote_clock: pull_response.remote_clock.clone(),
            })
        }
        .await;

        match sync_result {
            Ok(summary) => {
                write_peer_state(
                    catalog,
                    PeerReplicationState {
                        peer_node_id: summary.peer_node_id.clone(),
                        last_known_remote_clock: summary.remote_clock.clone(),
                        last_sent_clock: local_clock_before,
                        last_sync_started_at_unix_ms: Some(started_at),
                        last_sync_finished_at_unix_ms: Some(unix_time_ms()),
                        last_error: None,
                    },
                )
                .await?;

                Ok(summary)
            }
            Err(error) => {
                write_peer_state(
                    catalog,
                    PeerReplicationState {
                        peer_node_id: hello.node_id,
                        last_known_remote_clock: hello.current_clock,
                        last_sent_clock: local_clock_before,
                        last_sync_started_at_unix_ms: Some(started_at),
                        last_sync_finished_at_unix_ms: Some(unix_time_ms()),
                        last_error: Some(error.message.clone()),
                    },
                )
                .await?;
                Err(error)
            }
        }
    }

    pub async fn download_tracks(
        &mut self,
        catalog: &Catalog,
        track_ids: &[TrackId],
        blob_root: &Path,
    ) -> Result<BlobDownloadSummary, ReplicationError> {
        self.download_track_blobs(catalog, None, track_ids, blob_root)
            .await
    }

    pub async fn download_tracks_with_tag(
        &mut self,
        catalog: &Catalog,
        tag_id: &TagId,
        blob_root: &Path,
    ) -> Result<BlobDownloadSummary, ReplicationError> {
        let tracks = catalog
            .tracks_with_tag(tag_id)
            .await
            .map_err(catalog_error)?
            .into_iter()
            .map(|track| track.id)
            .collect::<Vec<_>>();

        self.download_track_blobs(catalog, Some(tag_id.clone()), &tracks, blob_root)
            .await
    }

    async fn download_track_blobs(
        &mut self,
        catalog: &Catalog,
        tag_id: Option<TagId>,
        track_ids: &[TrackId],
        blob_root: &Path,
    ) -> Result<BlobDownloadSummary, ReplicationError> {
        std::fs::create_dir_all(blob_root).map_err(|error| {
            ReplicationError::new(format!("failed to create blob directory: {error}"))
        })?;

        let mut downloaded_tracks = 0;
        let mut already_present_tracks = 0;
        let mut missing_remote_blobs = 0;

        for track_id in track_ids {
            let Some(track) = catalog.track(track_id).await.map_err(catalog_error)? else {
                missing_remote_blobs += 1;
                continue;
            };

            if catalog
                .blob_entry(&track.blob_id)
                .await
                .map_err(catalog_error)?
                .is_some_and(|entry| entry.status == BlobCacheStatus::Present)
            {
                already_present_tracks += 1;
                continue;
            }

            catalog
                .upsert_blob_entry(BlobCacheEntry {
                    blob_id: track.blob_id.clone(),
                    status: BlobCacheStatus::Downloading,
                    local_path: None,
                    size_bytes: Some(track.blob_size_bytes),
                })
                .await
                .map_err(catalog_error)?;

            match self
                .transport
                .fetch_blob(FetchBlob {
                    blob_id: track.blob_id.clone(),
                    size_bytes: track.blob_size_bytes,
                })
                .await
            {
                Ok(payload) => {
                    write_downloaded_blob(catalog, &payload, blob_root).await?;
                    downloaded_tracks += 1;
                }
                Err(error) if error.message.contains("unknown blob") => {
                    missing_remote_blobs += 1;
                    catalog
                        .upsert_blob_entry(BlobCacheEntry {
                            blob_id: track.blob_id.clone(),
                            status: BlobCacheStatus::Missing,
                            local_path: None,
                            size_bytes: Some(track.blob_size_bytes),
                        })
                        .await
                        .map_err(catalog_error)?;
                }
                Err(error) => {
                    catalog
                        .upsert_blob_entry(BlobCacheEntry {
                            blob_id: track.blob_id.clone(),
                            status: BlobCacheStatus::Missing,
                            local_path: None,
                            size_bytes: Some(track.blob_size_bytes),
                        })
                        .await
                        .map_err(catalog_error)?;
                    return Err(error);
                }
            }
        }

        Ok(BlobDownloadSummary {
            tag_id,
            requested_tracks: track_ids.len(),
            downloaded_tracks,
            already_present_tracks,
            missing_remote_blobs,
        })
    }
}

pub struct TcpJsonTransport {
    reader: BufReader<OwnedReadHalf>,
    writer: OwnedWriteHalf,
}

impl TcpJsonTransport {
    pub async fn connect(
        address: impl tokio::net::ToSocketAddrs,
    ) -> Result<Self, ReplicationError> {
        let stream = TcpStream::connect(address).await.map_err(io_error)?;
        let local_address = stream.local_addr().map_err(io_error)?;
        let peer_address = stream.peer_addr().map_err(io_error)?;
        eprintln!(
            "[tape-replication] opened replication transport local={} peer={}",
            local_address, peer_address
        );
        let (read_half, write_half) = stream.into_split();
        Ok(Self {
            reader: BufReader::new(read_half),
            writer: write_half,
        })
    }

    pub async fn fetch_database(
        &mut self,
        destination: &std::path::Path,
        size_bytes: u64,
        on_progress: impl Fn(u64, u64),
    ) -> Result<u64, ReplicationError> {
        let request = ReplicationRequest::FetchDatabase(FetchDatabase { size_bytes });
        let encoded = serde_json::to_string(&request)
            .map_err(|error| ReplicationError::new(format!("serde error: {error}")))?;
        eprintln!("[tape-replication] raw outgoing database request: {encoded}");
        self.writer
            .write_all(encoded.as_bytes())
            .await
            .map_err(io_error)?;
        self.writer.write_all(b"\n").await.map_err(io_error)?;
        self.writer.flush().await.map_err(io_error)?;

        let mut line = String::new();
        let bytes = self.reader.read_line(&mut line).await.map_err(io_error)?;
        if bytes == 0 {
            return Err(ReplicationError::new(
                "peer closed the connection before responding",
            ));
        }

        let raw_response = line.trim_end();
        eprintln!("[tape-replication] raw incoming database response header: {raw_response}");
        let response: ReplicationResponse =
            serde_json::from_str(raw_response).map_err(|error| {
                ReplicationError::new(format!(
                    "failed to decode peer response: {error}; payload={raw_response}"
                ))
            })?;

        let total_bytes = match response {
            ReplicationResponse::DatabaseHeader { size_bytes } => size_bytes,
            ReplicationResponse::Error { message } => return Err(ReplicationError::new(message)),
            other => {
                return Err(ReplicationError::new(format!(
                    "unexpected response: {other:?}"
                )));
            }
        };
        if total_bytes != size_bytes {
            return Err(ReplicationError::new(format!(
                "database size mismatch: requested {size_bytes} bytes, peer returned {total_bytes}"
            )));
        }

        if let Some(parent) = destination.parent() {
            tokio::fs::create_dir_all(parent).await.map_err(io_error)?;
        }

        let mut file = tokio::fs::File::create(destination)
            .await
            .map_err(io_error)?;
        let mut received: u64 = 0;
        let mut buf = [0u8; 64 * 1024];

        while received < total_bytes {
            let to_read = std::cmp::min(buf.len() as u64, total_bytes - received) as usize;
            let n = self
                .reader
                .read(&mut buf[..to_read])
                .await
                .map_err(io_error)?;
            if n == 0 {
                return Err(ReplicationError::new(
                    "connection closed during database transfer",
                ));
            }
            file.write_all(&buf[..n]).await.map_err(io_error)?;
            received += n as u64;
            on_progress(received, total_bytes);
        }

        file.flush().await.map_err(io_error)?;
        file.sync_all().await.map_err(|error| {
            ReplicationError::new(format!(
                "replication io error syncing downloaded database {}: {error}",
                destination.display()
            ))
        })?;
        drop(file);
        Ok(total_bytes)
    }

    async fn send_request(
        &mut self,
        request: ReplicationRequest,
    ) -> Result<ReplicationResponse, ReplicationError> {
        let encoded = serde_json::to_string(&request)
            .map_err(|error| ReplicationError::new(format!("serde error: {error}")))?;
        eprintln!(
            "[tape-replication] raw outgoing replication request at_unix_ms={}: {encoded}",
            unix_time_ms()
        );
        self.writer
            .write_all(encoded.as_bytes())
            .await
            .map_err(io_error)?;
        self.writer.write_all(b"\n").await.map_err(io_error)?;
        self.writer.flush().await.map_err(io_error)?;

        let mut line = String::new();
        let bytes = self.reader.read_line(&mut line).await.map_err(io_error)?;
        if bytes == 0 {
            return Err(ReplicationError::new(
                "peer closed the connection before responding",
            ));
        }

        serde_json::from_str(line.trim_end()).map_err(|error| {
            ReplicationError::new(format!("failed to decode peer response: {error}"))
        })
    }

    pub async fn control(
        &mut self,
        request: ControlRequest,
    ) -> Result<ControlResponse, ReplicationError> {
        match self
            .send_request(ReplicationRequest::Control(request))
            .await?
        {
            ReplicationResponse::Control(response) => Ok(response),
            ReplicationResponse::Error { message } => Err(ReplicationError::new(message)),
            other => Err(ReplicationError::new(format!(
                "unexpected control response: {other:?}"
            ))),
        }
    }
}

impl ReplicationTransport for TcpJsonTransport {
    async fn hello(&mut self, request: HelloRequest) -> Result<PeerHello, ReplicationError> {
        match self.control(ControlRequest::Hello(request)).await? {
            ControlResponse::Hello(response) => Ok(response),
            other => Err(ReplicationError::new(format!(
                "unexpected hello response: {other:?}"
            ))),
        }
    }

    async fn push_operations(
        &mut self,
        request: PushOperations,
    ) -> Result<PushOperationsAck, ReplicationError> {
        match self
            .control(ControlRequest::PushOperations(request))
            .await?
        {
            ControlResponse::PushOperations(response) => Ok(response),
            other => Err(ReplicationError::new(format!(
                "unexpected push response: {other:?}"
            ))),
        }
    }

    async fn pull_operations(
        &mut self,
        request: PullOperations,
    ) -> Result<PullOperationsResponse, ReplicationError> {
        match self
            .control(ControlRequest::PullOperations(request))
            .await?
        {
            ControlResponse::PullOperations(response) => Ok(response),
            other => Err(ReplicationError::new(format!(
                "unexpected pull response: {other:?}"
            ))),
        }
    }

    async fn fetch_blob(&mut self, request: FetchBlob) -> Result<BlobPayload, ReplicationError> {
        let expected_size_bytes = request.size_bytes;
        match self
            .send_request(ReplicationRequest::FetchBlob(request))
            .await?
        {
            ReplicationResponse::Blob(response) => {
                verify_payload_size("blob", expected_size_bytes, response.size_bytes)?;
                Ok(response)
            }
            ReplicationResponse::Error { message } => Err(ReplicationError::new(message)),
            other => Err(ReplicationError::new(format!(
                "unexpected blob response: {other:?}"
            ))),
        }
    }

    async fn fetch_track_artwork(
        &mut self,
        request: FetchTrackArtwork,
    ) -> Result<BlobPayload, ReplicationError> {
        let expected_size_bytes = request.size_bytes;
        match self
            .send_request(ReplicationRequest::FetchTrackArtwork(request))
            .await?
        {
            ReplicationResponse::Blob(response) => {
                verify_payload_size("track artwork", expected_size_bytes, response.size_bytes)?;
                Ok(response)
            }
            ReplicationResponse::Error { message } => Err(ReplicationError::new(message)),
            other => Err(ReplicationError::new(format!(
                "unexpected track artwork response: {other:?}"
            ))),
        }
    }
}

pub async fn serve_tcp_listener(
    listener: TcpListener,
    catalog: Arc<Catalog>,
    node_id: impl Into<NodeId>,
) -> Result<(), ReplicationError> {
    let service = Arc::new(TcpReplicationService {
        node_id: node_id.into(),
        catalog,
    });
    let mut connections = tokio::task::JoinSet::new();

    loop {
        tokio::select! {
            accepted = listener.accept() => {
                let (stream, _) = accepted.map_err(io_error)?;
                let service = service.clone();
                connections.spawn(async move { service.handle_connection(stream).await });
            }
            Some(result) = connections.join_next(), if !connections.is_empty() => {
                match result {
                    Ok(Err(error)) => eprintln!("replication connection error: {error}"),
                    Err(error) if !error.is_cancelled() => {
                        eprintln!("replication connection task failed: {error}");
                    }
                    _ => {}
                }
            }
        }
    }
}

struct TcpReplicationService {
    node_id: NodeId,
    catalog: Arc<Catalog>,
}

impl TcpReplicationService {
    async fn handle_connection(&self, stream: TcpStream) -> Result<(), ReplicationError> {
        let (read_half, mut write_half) = stream.into_split();
        let mut reader = BufReader::new(read_half);

        loop {
            let mut line = String::new();
            let bytes = reader.read_line(&mut line).await.map_err(io_error)?;
            if bytes == 0 {
                return Ok(());
            }

            let response = match serde_json::from_str::<ReplicationRequest>(line.trim_end()) {
                Ok(ReplicationRequest::FetchDatabase(request)) => {
                    match self
                        .write_database_snapshot(&mut write_half, request.size_bytes)
                        .await
                    {
                        Ok(()) => return Ok(()),
                        Err(error) => ReplicationResponse::Error {
                            message: error.message,
                        },
                    }
                }
                Ok(request) => self.handle_request(request).await,
                Err(error) => ReplicationResponse::Error {
                    message: format!("invalid request: {error}"),
                },
            };

            let encoded = serde_json::to_string(&response)
                .map_err(|error| ReplicationError::new(format!("serde error: {error}")))?;
            write_half
                .write_all(encoded.as_bytes())
                .await
                .map_err(io_error)?;
            write_half.write_all(b"\n").await.map_err(io_error)?;
            write_half.flush().await.map_err(io_error)?;
        }
    }

    async fn write_database_snapshot(
        &self,
        write_half: &mut OwnedWriteHalf,
        expected_size_bytes: u64,
    ) -> Result<(), ReplicationError> {
        let db_path = self.catalog.db_path().to_owned();
        let snapshot_path = transfer_snapshot_path(&db_path)?;
        let snapshot = match self
            .catalog
            .export_database_snapshot(&snapshot_path)
            .await
            .map_err(|error| ReplicationError::new(error.to_string()))
        {
            Ok(snapshot) => snapshot,
            Err(error) => {
                let _ = tokio::fs::remove_file(&snapshot_path).await;
                return Err(error);
            }
        };
        if snapshot.size_bytes != expected_size_bytes {
            let _ = tokio::fs::remove_file(&snapshot.path).await;
            return Err(ReplicationError::new(format!(
                "database size changed: requested {expected_size_bytes} bytes, snapshot has {}",
                snapshot.size_bytes
            )));
        }
        let response = ReplicationResponse::DatabaseHeader {
            size_bytes: snapshot.size_bytes,
        };
        let encoded = serde_json::to_string(&response)
            .map_err(|error| ReplicationError::new(format!("serde error: {error}")))?;
        write_half
            .write_all(encoded.as_bytes())
            .await
            .map_err(io_error)?;
        write_half.write_all(b"\n").await.map_err(io_error)?;
        write_half.flush().await.map_err(io_error)?;

        let mut file = tokio::fs::File::open(&snapshot.path)
            .await
            .map_err(io_error)?;
        tokio::io::copy(&mut file, write_half)
            .await
            .map_err(io_error)?;
        write_half.flush().await.map_err(io_error)?;
        let _ = tokio::fs::remove_file(&snapshot.path).await;
        Ok(())
    }

    async fn handle_request(&self, request: ReplicationRequest) -> ReplicationResponse {
        match self.handle_request_inner(request).await {
            Ok(response) => response,
            Err(error) => ReplicationResponse::Error {
                message: error.message,
            },
        }
    }

    async fn handle_request_inner(
        &self,
        request: ReplicationRequest,
    ) -> Result<ReplicationResponse, ReplicationError> {
        match request {
            ReplicationRequest::Control(request) => self.handle_control(request).await,
            ReplicationRequest::FetchBlob(request) => {
                let payload = read_blob_payload(&self.catalog, &request.blob_id).await?;
                verify_payload_size("blob", request.size_bytes, payload.size_bytes)?;
                Ok(ReplicationResponse::Blob(payload))
            }
            ReplicationRequest::FetchTrackArtwork(request) => {
                let payload = read_track_artwork_payload(&self.catalog, &request.track_id).await?;
                verify_payload_size("track artwork", request.size_bytes, payload.size_bytes)?;
                Ok(ReplicationResponse::Blob(payload))
            }
            ReplicationRequest::FetchDatabase(_) => Err(ReplicationError::new(
                "database fetch must be handled by the streaming path",
            )),
        }
    }

    async fn handle_control(
        &self,
        request: ControlRequest,
    ) -> Result<ReplicationResponse, ReplicationError> {
        let response = match request {
            ControlRequest::Hello(request) => {
                self.observe_peer(
                    request.node_id.clone(),
                    request.current_clock,
                    VersionVector::default(),
                    None,
                )
                .await?;

                let local_clock = self.catalog.current_clock().await.map_err(catalog_error)?;
                ControlResponse::Hello(PeerHello {
                    device_id: self.catalog.device_id().clone(),
                    node_id: self.node_id.clone(),
                    current_clock: local_clock,
                })
            }
            ControlRequest::PushOperations(request) => {
                let mut accepted = Vec::<OpId>::new();
                for operation in request.operations {
                    match self
                        .catalog
                        .apply_remote_operation(operation.clone())
                        .await
                        .map_err(catalog_error)?
                    {
                        ApplyOutcome::Applied => accepted.push(operation.id),
                        ApplyOutcome::Duplicate => {}
                    }
                }

                let local_clock = self.catalog.current_clock().await.map_err(catalog_error)?;
                self.observe_peer(
                    request.sender_node_id,
                    request.sender_clock,
                    local_clock.clone(),
                    None,
                )
                .await?;

                ControlResponse::PushOperations(PushOperationsAck {
                    accepted,
                    remote_clock: local_clock,
                })
            }
            ControlRequest::PullOperations(request) => {
                let operations = self
                    .catalog
                    .all_operations()
                    .await
                    .map_err(catalog_error)?
                    .into_iter()
                    .filter(|operation| !request.known_clock.contains(&operation.id))
                    .collect::<Vec<_>>();
                let local_clock = self.catalog.current_clock().await.map_err(catalog_error)?;

                self.observe_peer(
                    request.sender_node_id,
                    request.sender_clock,
                    local_clock.clone(),
                    None,
                )
                .await?;

                ControlResponse::PullOperations(PullOperationsResponse {
                    operations,
                    remote_clock: local_clock,
                })
            }
        };
        Ok(ReplicationResponse::Control(response))
    }

    async fn observe_peer(
        &self,
        peer_node_id: NodeId,
        peer_clock: VersionVector,
        last_sent_clock: VersionVector,
        last_error: Option<String>,
    ) -> Result<(), ReplicationError> {
        write_peer_state(
            &self.catalog,
            PeerReplicationState {
                peer_node_id,
                last_known_remote_clock: peer_clock,
                last_sent_clock,
                last_sync_started_at_unix_ms: None,
                last_sync_finished_at_unix_ms: Some(unix_time_ms()),
                last_error,
            },
        )
        .await
    }
}

fn verify_payload_size(
    kind: &str,
    expected_size_bytes: u64,
    actual_size_bytes: u64,
) -> Result<(), ReplicationError> {
    if actual_size_bytes == expected_size_bytes {
        return Ok(());
    }

    Err(ReplicationError::new(format!(
        "{kind} size mismatch: requested {expected_size_bytes} bytes, payload has {actual_size_bytes}"
    )))
}

fn transfer_snapshot_path(db_path: &Path) -> Result<std::path::PathBuf, ReplicationError> {
    let parent = db_path.parent().unwrap_or_else(|| Path::new("."));
    let file_name = db_path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("catalog.db");
    let suffix = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|error| ReplicationError::new(format!("system clock before unix epoch: {error}")))?
        .as_nanos();
    Ok(parent.join(format!("{file_name}.transfer-{suffix}.db")))
}

async fn write_peer_state(
    catalog: &Catalog,
    state: PeerReplicationState,
) -> Result<(), ReplicationError> {
    catalog
        .write_replication_state(&state)
        .await
        .map_err(catalog_error)
}

async fn read_blob_payload(
    catalog: &Catalog,
    blob_id: &BlobId,
) -> Result<BlobPayload, ReplicationError> {
    let Some(entry) = catalog.blob_entry(blob_id).await.map_err(catalog_error)? else {
        return Err(ReplicationError::new(format!("unknown blob {}", blob_id.0)));
    };

    if entry.status != BlobCacheStatus::Present {
        return Err(ReplicationError::new(format!(
            "blob {} is not available locally",
            blob_id.0
        )));
    }

    let Some(local_path) = entry.local_path else {
        return Err(ReplicationError::new(format!(
            "blob {} has no local path",
            blob_id.0
        )));
    };

    let bytes = std::fs::read(&local_path).map_err(|error| {
        ReplicationError::new(format!("failed to read blob {}: {error}", blob_id.0))
    })?;
    let metadata = catalog
        .blob_metadata(blob_id)
        .await
        .map_err(catalog_error)?
        .ok_or_else(|| ReplicationError::new(format!("blob {} has no size metadata", blob_id.0)))?;
    if bytes.len() as u64 != metadata.size_bytes {
        return Err(ReplicationError::new(format!(
            "blob {} size mismatch: catalog has {} bytes, file has {}",
            blob_id.0,
            metadata.size_bytes,
            bytes.len()
        )));
    }
    let file_extension = local_path
        .extension()
        .and_then(|extension| extension.to_str())
        .map(|extension| extension.to_ascii_lowercase());

    Ok(BlobPayload {
        blob_id: blob_id.clone(),
        size_bytes: metadata.size_bytes,
        file_extension,
        base64_data: base64::engine::general_purpose::STANDARD.encode(bytes),
    })
}

async fn read_track_artwork_payload(
    catalog: &Catalog,
    track_id: &TrackId,
) -> Result<BlobPayload, ReplicationError> {
    let Some(track) = catalog.track(track_id).await.map_err(catalog_error)? else {
        return Err(ReplicationError::new(format!(
            "unknown track {}",
            track_id.0
        )));
    };

    if let Some(cover_art_blob_id) = &track.cover_art {
        if let Ok(payload) = read_blob_payload(catalog, cover_art_blob_id).await {
            return Ok(payload);
        }
    }

    let audio_path = match &track.source {
        TrackSource::LocalFile { path } => Some(path.clone()),
        TrackSource::CachedBlob { blob_id } | TrackSource::RemoteBlob { blob_id, .. } => catalog
            .blob_entry(blob_id)
            .await
            .map_err(catalog_error)?
            .and_then(|entry| entry.local_path),
        TrackSource::Missing => catalog
            .blob_entry(&track.blob_id)
            .await
            .map_err(catalog_error)?
            .and_then(|entry| entry.local_path),
    }
    .filter(|path| path.exists());

    let Some(audio_path) = audio_path else {
        return Err(ReplicationError::new(format!(
            "track {} has no local audio file to extract artwork from",
            track_id.0
        )));
    };

    if let Ok(tagged_file) = read_from_path(&audio_path) {
        if let Some(tag) = tagged_file
            .primary_tag()
            .or_else(|| tagged_file.first_tag())
        {
            if let Some(picture) = tag
                .get_picture_type(PictureType::CoverFront)
                .or_else(|| tag.pictures().first())
            {
                let file_extension = picture
                    .mime_type()
                    .and_then(|mime_type| mime_type.ext())
                    .map(str::to_owned)
                    .or_else(|| Some("img".to_owned()));

                return Ok(blob_payload_from_artwork_bytes(
                    picture.data().to_vec(),
                    file_extension,
                ));
            }
        }
    }

    let Some(sidecar_path) = find_sidecar_artwork_path(&audio_path) else {
        return Err(ReplicationError::new(format!(
            "track {} has no embedded or sidecar artwork",
            track_id.0
        )));
    };

    let bytes = std::fs::read(&sidecar_path).map_err(|error| {
        ReplicationError::new(format!(
            "failed to read sidecar artwork for track {}: {error}",
            track_id.0
        ))
    })?;
    let file_extension = sidecar_path
        .extension()
        .and_then(|extension| extension.to_str())
        .map(|extension| extension.to_ascii_lowercase())
        .or_else(|| Some("img".to_owned()));

    Ok(blob_payload_from_artwork_bytes(bytes, file_extension))
}

fn blob_payload_from_artwork_bytes(bytes: Vec<u8>, file_extension: Option<String>) -> BlobPayload {
    let blob_id = BlobId(format!("blake3:{}", blake3::hash(&bytes).to_hex()));

    BlobPayload {
        blob_id,
        size_bytes: bytes.len() as u64,
        file_extension,
        base64_data: base64::engine::general_purpose::STANDARD.encode(bytes),
    }
}

fn find_sidecar_artwork_path(audio_path: &Path) -> Option<std::path::PathBuf> {
    let parent = audio_path.parent()?;
    let candidates = ["folder", "cover", "front"];

    for entry in std::fs::read_dir(parent).ok()? {
        let entry = entry.ok()?;
        if !entry.file_type().ok()?.is_file() {
            continue;
        }

        let path = entry.path();
        let stem = path.file_stem()?.to_str()?.to_ascii_lowercase();
        let extension = path.extension()?.to_str()?.to_ascii_lowercase();

        if candidates.contains(&stem.as_str())
            && matches!(extension.as_str(), "jpg" | "jpeg" | "png")
        {
            return Some(path);
        }
    }

    None
}

async fn write_downloaded_blob(
    catalog: &Catalog,
    payload: &BlobPayload,
    blob_root: &Path,
) -> Result<(), ReplicationError> {
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(payload.base64_data.as_bytes())
        .map_err(|error| {
            ReplicationError::new(format!("failed to decode blob payload: {error}"))
        })?;
    verify_blob_hash(&payload.blob_id, &bytes)?;

    std::fs::create_dir_all(blob_root)
        .map_err(|error| ReplicationError::new(format!("failed to create blob root: {error}")))?;
    let relative_name = blob_file_name(&payload.blob_id, payload.file_extension.as_deref());
    let target_path = blob_root.join(relative_name);
    let temp_path = target_path.with_extension(format!(
        "{}.part",
        target_path
            .extension()
            .and_then(|extension| extension.to_str())
            .unwrap_or("blob")
    ));

    std::fs::write(&temp_path, &bytes).map_err(|error| {
        ReplicationError::new(format!("failed to write blob temp file: {error}"))
    })?;
    std::fs::rename(&temp_path, &target_path)
        .map_err(|error| ReplicationError::new(format!("failed to commit blob file: {error}")))?;

    catalog
        .upsert_blob_entry(BlobCacheEntry {
            blob_id: payload.blob_id.clone(),
            status: BlobCacheStatus::Present,
            local_path: Some(target_path),
            size_bytes: Some(payload.size_bytes),
        })
        .await
        .map_err(catalog_error)
}

fn verify_blob_hash(blob_id: &BlobId, bytes: &[u8]) -> Result<(), ReplicationError> {
    let expected = blob_id.0.strip_prefix("blake3:").ok_or_else(|| {
        ReplicationError::new(format!("unsupported blob identifier {}", blob_id.0))
    })?;
    let actual = blake3::hash(bytes).to_hex().to_string();
    if actual != expected {
        return Err(ReplicationError::new(format!(
            "blob {} failed integrity verification",
            blob_id.0
        )));
    }
    Ok(())
}

fn blob_file_name(blob_id: &BlobId, file_extension: Option<&str>) -> String {
    let stem = blob_id
        .0
        .strip_prefix("blake3:")
        .unwrap_or(blob_id.0.as_str());
    match file_extension {
        Some(extension) if !extension.is_empty() => format!("{stem}.{extension}"),
        _ => stem.to_owned(),
    }
}

fn unix_time_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as i64)
        .unwrap_or_default()
}

fn io_error(error: std::io::Error) -> ReplicationError {
    ReplicationError::new(format!("io error: {error}"))
}

fn catalog_error(error: tape_catalog::CatalogError) -> ReplicationError {
    ReplicationError::new(format!("catalog error: {error:?}"))
}

#[cfg(test)]
mod tests;

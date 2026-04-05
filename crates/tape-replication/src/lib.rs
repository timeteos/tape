#![allow(async_fn_in_trait)]

use std::fmt;
use std::path::Path;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use base64::Engine;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::tcp::{OwnedReadHalf, OwnedWriteHalf};
use tokio::net::{TcpListener, TcpStream};

use tape_catalog::{ApplyOutcome, CatalogEngine};
use tape_core::{BlobId, NodeId, OpId, TagId, VersionVector};
use tape_protocol::{
    BlobPayload, FetchBlob, HelloRequest, PeerHello, PullOperations, PullOperationsResponse,
    PushOperations, PushOperationsAck, ReplicationRequest, ReplicationResponse,
};
use tape_store::{
    BlobCacheEntry, BlobCacheStatus, BlobStore, CatalogStore, PeerReplicationState, StoreError,
};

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
    pub tag_id: TagId,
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

    pub async fn sync_once<Store>(
        &mut self,
        catalog: &CatalogEngine<Store>,
    ) -> Result<SyncSummary, ReplicationError>
    where
        Store: CatalogStore,
    {
        let started_at = unix_time_ms();
        let local_state_before = catalog.store().read_state().await.map_err(store_error)?;
        let local_clock_before = local_state_before.clock.clone();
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
                .store()
                .all_operations()
                .await
                .map_err(store_error)?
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

            let local_clock_before_pull = catalog
                .store()
                .read_state()
                .await
                .map_err(store_error)?
                .clock;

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
                match catalog.apply(operation).await.map_err(catalog_error)? {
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

    pub async fn download_tracks_with_tag<Store>(
        &mut self,
        catalog: &CatalogEngine<Store>,
        tag_id: &TagId,
        blob_root: &Path,
    ) -> Result<BlobDownloadSummary, ReplicationError>
    where
        Store: CatalogStore + BlobStore,
    {
        std::fs::create_dir_all(blob_root).map_err(|error| {
            ReplicationError::new(format!("failed to create blob directory: {error}"))
        })?;

        let mut downloaded_tracks = 0;
        let mut already_present_tracks = 0;
        let mut missing_remote_blobs = 0;

        for track in catalog
            .tracks_with_tag(tag_id)
            .await
            .map_err(catalog_error)?
        {
            if catalog
                .store()
                .has_blob(&track.blob_id)
                .await
                .map_err(store_error)?
            {
                already_present_tracks += 1;
                continue;
            }

            match self
                .transport
                .fetch_blob(FetchBlob {
                    blob_id: track.blob_id.clone(),
                })
                .await
            {
                Ok(payload) => {
                    write_downloaded_blob(catalog, &payload, blob_root).await?;
                    downloaded_tracks += 1;
                }
                Err(error) if error.message.contains("unknown blob") => {
                    missing_remote_blobs += 1;
                }
                Err(error) => return Err(error),
            }
        }

        Ok(BlobDownloadSummary {
            tag_id: tag_id.clone(),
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
        let (read_half, write_half) = stream.into_split();
        Ok(Self {
            reader: BufReader::new(read_half),
            writer: write_half,
        })
    }

    async fn send_request(
        &mut self,
        request: ReplicationRequest,
    ) -> Result<ReplicationResponse, ReplicationError> {
        let encoded = serde_json::to_string(&request)
            .map_err(|error| ReplicationError::new(format!("serde error: {error}")))?;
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
}

impl ReplicationTransport for TcpJsonTransport {
    async fn hello(&mut self, request: HelloRequest) -> Result<PeerHello, ReplicationError> {
        match self
            .send_request(ReplicationRequest::Hello(request))
            .await?
        {
            ReplicationResponse::Hello(response) => Ok(response),
            ReplicationResponse::Error { message } => Err(ReplicationError::new(message)),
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
            .send_request(ReplicationRequest::PushOperations(request))
            .await?
        {
            ReplicationResponse::PushOperationsAck(response) => Ok(response),
            ReplicationResponse::Error { message } => Err(ReplicationError::new(message)),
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
            .send_request(ReplicationRequest::PullOperations(request))
            .await?
        {
            ReplicationResponse::PullOperations(response) => Ok(response),
            ReplicationResponse::Error { message } => Err(ReplicationError::new(message)),
            other => Err(ReplicationError::new(format!(
                "unexpected pull response: {other:?}"
            ))),
        }
    }

    async fn fetch_blob(&mut self, request: FetchBlob) -> Result<BlobPayload, ReplicationError> {
        match self
            .send_request(ReplicationRequest::FetchBlob(request))
            .await?
        {
            ReplicationResponse::Blob(response) => Ok(response),
            ReplicationResponse::Error { message } => Err(ReplicationError::new(message)),
            other => Err(ReplicationError::new(format!(
                "unexpected blob response: {other:?}"
            ))),
        }
    }
}

pub async fn serve_tcp_listener<Store>(
    listener: TcpListener,
    catalog: Arc<CatalogEngine<Store>>,
    node_id: impl Into<NodeId>,
) -> Result<(), ReplicationError>
where
    Store: CatalogStore + BlobStore + Send + Sync + 'static,
{
    let service = Arc::new(ReplicationService {
        node_id: node_id.into(),
        catalog,
    });

    loop {
        let (stream, _) = listener.accept().await.map_err(io_error)?;
        if let Err(error) = service.handle_connection(stream).await {
            eprintln!("replication connection error: {error}");
        }
    }
}

struct ReplicationService<Store> {
    node_id: NodeId,
    catalog: Arc<CatalogEngine<Store>>,
}

impl<Store> ReplicationService<Store>
where
    Store: CatalogStore + BlobStore + Send + Sync + 'static,
{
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
            ReplicationRequest::Hello(request) => {
                self.observe_peer(
                    request.node_id.clone(),
                    request.current_clock,
                    VersionVector::default(),
                    None,
                )
                .await?;

                let local_clock = self
                    .catalog
                    .store()
                    .read_state()
                    .await
                    .map_err(store_error)?
                    .clock;
                Ok(ReplicationResponse::Hello(PeerHello {
                    device_id: self.catalog.device_id().clone(),
                    node_id: self.node_id.clone(),
                    current_clock: local_clock,
                }))
            }
            ReplicationRequest::PushOperations(request) => {
                let mut accepted = Vec::<OpId>::new();
                for operation in request.operations {
                    match self
                        .catalog
                        .apply(operation.clone())
                        .await
                        .map_err(catalog_error)?
                    {
                        ApplyOutcome::Applied => accepted.push(operation.id),
                        ApplyOutcome::Duplicate => {}
                    }
                }

                let local_clock = self
                    .catalog
                    .store()
                    .read_state()
                    .await
                    .map_err(store_error)?
                    .clock;
                self.observe_peer(
                    request.sender_node_id,
                    request.sender_clock,
                    local_clock.clone(),
                    None,
                )
                .await?;

                Ok(ReplicationResponse::PushOperationsAck(PushOperationsAck {
                    accepted,
                    remote_clock: local_clock,
                }))
            }
            ReplicationRequest::PullOperations(request) => {
                let operations = self
                    .catalog
                    .store()
                    .all_operations()
                    .await
                    .map_err(store_error)?
                    .into_iter()
                    .filter(|operation| !request.known_clock.contains(&operation.id))
                    .collect::<Vec<_>>();
                let local_clock = self
                    .catalog
                    .store()
                    .read_state()
                    .await
                    .map_err(store_error)?
                    .clock;

                self.observe_peer(
                    request.sender_node_id,
                    request.sender_clock,
                    local_clock.clone(),
                    None,
                )
                .await?;

                Ok(ReplicationResponse::PullOperations(
                    PullOperationsResponse {
                        operations,
                        remote_clock: local_clock,
                    },
                ))
            }
            ReplicationRequest::FetchBlob(request) => {
                let payload = read_blob_payload(self.catalog.store(), &request.blob_id).await?;
                Ok(ReplicationResponse::Blob(payload))
            }
        }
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

async fn write_peer_state<Store>(
    catalog: &CatalogEngine<Store>,
    state: PeerReplicationState,
) -> Result<(), ReplicationError>
where
    Store: CatalogStore,
{
    catalog
        .store()
        .write_replication_state(&state)
        .await
        .map_err(store_error)
}

async fn read_blob_payload<Store>(
    store: &Store,
    blob_id: &BlobId,
) -> Result<BlobPayload, ReplicationError>
where
    Store: BlobStore,
{
    let Some(entry) = store.read_blob_entry(blob_id).await.map_err(store_error)? else {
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
    let size_bytes = entry.size_bytes.unwrap_or(bytes.len() as u64);
    let file_extension = local_path
        .extension()
        .and_then(|extension| extension.to_str())
        .map(|extension| extension.to_ascii_lowercase());

    Ok(BlobPayload {
        blob_id: blob_id.clone(),
        size_bytes,
        file_extension,
        base64_data: base64::engine::general_purpose::STANDARD.encode(bytes),
    })
}

async fn write_downloaded_blob<Store>(
    catalog: &CatalogEngine<Store>,
    payload: &BlobPayload,
    blob_root: &Path,
) -> Result<(), ReplicationError>
where
    Store: CatalogStore + BlobStore,
{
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
        .store()
        .upsert_blob_entry(&BlobCacheEntry {
            blob_id: payload.blob_id.clone(),
            status: BlobCacheStatus::Present,
            local_path: Some(target_path),
            size_bytes: Some(payload.size_bytes),
        })
        .await
        .map_err(store_error)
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

fn store_error(error: StoreError) -> ReplicationError {
    ReplicationError::new(format!("store error: {error}"))
}

fn catalog_error(error: tape_catalog::CatalogError) -> ReplicationError {
    ReplicationError::new(format!("catalog error: {error:?}"))
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use tape_core::{TagId, TrackId, TrackRegistration, TrackSource};
    use tape_import::import_path;
    use tape_store::InMemoryStore;
    use tempfile::tempdir;

    fn workspace_root() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .parent()
            .unwrap()
            .to_path_buf()
    }

    #[tokio::test]
    async fn sync_once_transfers_tracks_to_the_peer() {
        tokio::task::LocalSet::new()
            .run_until(async {
                let catalog_a = Arc::new(CatalogEngine::new("desktop-a", InMemoryStore::default()));
                let catalog_b = Arc::new(CatalogEngine::new("desktop-b", InMemoryStore::default()));
                catalog_a
                    .register_track(TrackRegistration::minimal(
                        "track-a",
                        "blob-a",
                        "Track A",
                        "artist-a",
                        "Artist A",
                        TrackSource::Missing,
                    ))
                    .await
                    .unwrap();

                let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
                let address = listener.local_addr().unwrap();
                let server = tokio::task::spawn_local(serve_tcp_listener(
                    listener,
                    catalog_b.clone(),
                    "node-b",
                ));

                let transport = TcpJsonTransport::connect(address).await.unwrap();
                let mut replicator = Replicator::new("node-a", transport);
                let summary = replicator.sync_once(&catalog_a).await.unwrap();

                assert_eq!(summary.peer_node_id, NodeId::from("node-b"));
                assert_eq!(catalog_b.list_tracks().await.unwrap().len(), 1);
                assert_eq!(
                    catalog_b.list_tracks().await.unwrap()[0].title,
                    "Track A".to_owned()
                );

                let peer_state = catalog_a
                    .store()
                    .read_replication_state(&NodeId::from("node-b"))
                    .await
                    .unwrap()
                    .unwrap();
                assert!(peer_state.last_error.is_none());

                server.abort();
            })
            .await;
    }

    #[tokio::test]
    async fn sync_once_is_bidirectional() {
        tokio::task::LocalSet::new()
            .run_until(async {
                let catalog_a = Arc::new(CatalogEngine::new("desktop-a", InMemoryStore::default()));
                let catalog_b = Arc::new(CatalogEngine::new("desktop-b", InMemoryStore::default()));

                catalog_a
                    .register_track(TrackRegistration::minimal(
                        "track-a",
                        "blob-a",
                        "Track A",
                        "artist-a",
                        "Artist A",
                        TrackSource::Missing,
                    ))
                    .await
                    .unwrap();
                catalog_b
                    .register_track(TrackRegistration::minimal(
                        "track-b",
                        "blob-b",
                        "Track B",
                        "artist-b",
                        "Artist B",
                        TrackSource::Missing,
                    ))
                    .await
                    .unwrap();
                catalog_b
                    .register_tag("tag-shared", "shared")
                    .await
                    .unwrap();
                catalog_b
                    .add_tag_to_track("track-b", "tag-shared")
                    .await
                    .unwrap();

                let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
                let address = listener.local_addr().unwrap();
                let server = tokio::task::spawn_local(serve_tcp_listener(
                    listener,
                    catalog_b.clone(),
                    "node-b",
                ));

                let transport = TcpJsonTransport::connect(address).await.unwrap();
                let mut replicator = Replicator::new("node-a", transport);
                let summary = replicator.sync_once(&catalog_a).await.unwrap();

                assert_eq!(summary.pushed_operations, 1);
                assert_eq!(summary.pulled_operations, 3);
                assert_eq!(catalog_a.list_tracks().await.unwrap().len(), 2);
                assert_eq!(catalog_b.list_tracks().await.unwrap().len(), 2);
                let pulled_track = catalog_a
                    .track(&TrackId::from("track-b"))
                    .await
                    .unwrap()
                    .unwrap();
                assert_eq!(pulled_track.tags, vec![TagId::from("tag-shared")]);

                let peer_state_on_b = catalog_b
                    .store()
                    .read_replication_state(&NodeId::from("node-a"))
                    .await
                    .unwrap()
                    .unwrap();
                assert!(
                    peer_state_on_b
                        .last_known_remote_clock
                        .contains(&OpId::new("desktop-a", 1))
                );

                server.abort();
            })
            .await;
    }

    #[tokio::test]
    async fn tagged_blob_downloads_flow_between_a_and_b() {
        tokio::task::LocalSet::new()
            .run_until(async {
                let tag_id = TagId::from("tag-to-download");
                let catalog_a = Arc::new(CatalogEngine::new("device-a", InMemoryStore::default()));
                let catalog_b = Arc::new(CatalogEngine::new("device-b", InMemoryStore::default()));
                let blob_root_a = tempdir().unwrap();
                let blob_root_b = tempdir().unwrap();

                catalog_a
                    .register_tag(tag_id.clone(), "to-download")
                    .await
                    .unwrap();
                import_path(
                    &catalog_a,
                    workspace_root().join("testdata/simple_track/Pale Blue - Dive.mp3"),
                )
                .await
                .unwrap();
                import_path(
                    &catalog_a,
                    workspace_root().join(
                        "testdata/full_albums/Thylacine - Transsiberian/Thylacine - Transsiberian - 01 Introduction.mp3",
                    ),
                )
                .await
                .unwrap();

                let tracks_on_a = catalog_a.list_tracks().await.unwrap();
                assert_eq!(tracks_on_a.len(), 2);
                let dive_on_a = tracks_on_a
                    .iter()
                    .find(|track| track.title == "Dive")
                    .unwrap()
                    .id
                    .clone();
                let introduction_on_a = tracks_on_a
                    .iter()
                    .find(|track| track.title == "Introduction")
                    .unwrap()
                    .id
                    .clone();
                catalog_a
                    .add_tag_to_track(dive_on_a.clone(), tag_id.clone())
                    .await
                    .unwrap();

                let listener_a = TcpListener::bind("127.0.0.1:0").await.unwrap();
                let address_a = listener_a.local_addr().unwrap();
                let server_a = tokio::task::spawn_local(serve_tcp_listener(
                    listener_a,
                    catalog_a.clone(),
                    "node-a",
                ));

                let listener_b = TcpListener::bind("127.0.0.1:0").await.unwrap();
                let address_b = listener_b.local_addr().unwrap();
                let server_b = tokio::task::spawn_local(serve_tcp_listener(
                    listener_b,
                    catalog_b.clone(),
                    "node-b",
                ));

                let summary_b = {
                    let mut sync_b_from_a = Replicator::new(
                        "node-b",
                        TcpJsonTransport::connect(address_a).await.unwrap(),
                    );
                    sync_b_from_a.sync_once(&catalog_b).await.unwrap()
                };
                assert_eq!(summary_b.pulled_operations, 4);
                assert_eq!(catalog_b.list_tracks().await.unwrap().len(), 2);
                assert!(!catalog_b
                    .store()
                    .has_blob(
                        &catalog_b
                            .track(&dive_on_a)
                            .await
                            .unwrap()
                            .unwrap()
                            .blob_id,
                    )
                    .await
                    .unwrap());

                let download_b_summary = {
                    let mut download_b_from_a = Replicator::new(
                        "node-b",
                        TcpJsonTransport::connect(address_a).await.unwrap(),
                    );
                    download_b_from_a
                        .download_tracks_with_tag(&catalog_b, &tag_id, blob_root_b.path())
                        .await
                        .unwrap()
                };
                assert_eq!(download_b_summary.downloaded_tracks, 1);
                assert_eq!(download_b_summary.already_present_tracks, 0);
                assert_eq!(download_b_summary.missing_remote_blobs, 0);

                let dive_on_b = catalog_b.track(&dive_on_a).await.unwrap().unwrap();
                assert!(catalog_b.store().has_blob(&dive_on_b.blob_id).await.unwrap());
                let introduction_on_b = catalog_b
                    .track(&introduction_on_a)
                    .await
                    .unwrap()
                    .unwrap();
                assert!(!catalog_b
                    .store()
                    .has_blob(&introduction_on_b.blob_id)
                    .await
                    .unwrap());

                catalog_b
                    .register_tag(tag_id.clone(), "to-download")
                    .await
                    .unwrap();
                import_path(
                    &catalog_b,
                    workspace_root().join(
                        "testdata/full_albums/Thylacine - Transsiberian/Thylacine - Transsiberian - 02 Train.mp3",
                    ),
                )
                .await
                .unwrap();
                let intro_on_b = catalog_b
                    .list_tracks()
                    .await
                    .unwrap()
                    .into_iter()
                    .find(|track| track.title == "Train" && track.artist_name == "Thylacine")
                    .unwrap()
                    .id;
                catalog_b
                    .add_tag_to_track(intro_on_b.clone(), tag_id.clone())
                    .await
                    .unwrap();

                let summary_a = {
                    let mut sync_a_from_b = Replicator::new(
                        "node-a",
                        TcpJsonTransport::connect(address_b).await.unwrap(),
                    );
                    sync_a_from_b.sync_once(&catalog_a).await.unwrap()
                };
                assert!(summary_a.pulled_operations >= 2);
                assert_eq!(catalog_a.list_tracks().await.unwrap().len(), 3);

                let intro_on_a = catalog_a.track(&intro_on_b).await.unwrap().unwrap();
                assert!(!catalog_a
                    .store()
                    .has_blob(&intro_on_a.blob_id)
                    .await
                    .unwrap());

                let download_a_summary = {
                    let mut download_a_from_b = Replicator::new(
                        "node-a",
                        TcpJsonTransport::connect(address_b).await.unwrap(),
                    );
                    download_a_from_b
                        .download_tracks_with_tag(&catalog_a, &tag_id, blob_root_a.path())
                        .await
                        .unwrap()
                };
                assert_eq!(download_a_summary.downloaded_tracks, 1);
                assert_eq!(download_a_summary.already_present_tracks, 1);
                assert_eq!(download_a_summary.missing_remote_blobs, 0);
                assert!(catalog_a.store().has_blob(&intro_on_a.blob_id).await.unwrap());

                server_a.abort();
                server_b.abort();
            })
            .await;
    }
}

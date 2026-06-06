use std::net::SocketAddr;
use std::sync::Arc;

use tape_catalog::{BlobCacheEntry, BlobCacheStatus, Catalog, KnownPeer};
use tape_core::{PeerConnectionState, TrackId};
use tape_storage::TapeStorage;

use crate::{
    BlobDownloadSummary, ConnectionService, PairedPeer, ReplicationError, ReplicationFuture,
    ReplicationManager,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlobDownloadRequest {
    pub track_ids: Vec<TrackId>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArtworkDownloadRequest {
    pub track_ids: Vec<TrackId>,
}

pub trait BlobTransferService: Send + Sync {
    fn request_download<'a>(
        &'a self,
        request: BlobDownloadRequest,
    ) -> ReplicationFuture<'a, Result<BlobDownloadSummary, ReplicationError>>;

    fn request_artwork_download<'a>(
        &'a self,
        request: ArtworkDownloadRequest,
    ) -> ReplicationFuture<'a, Result<BlobDownloadSummary, ReplicationError>>;

    fn cancel_download<'a>(
        &'a self,
        operation_id: String,
    ) -> ReplicationFuture<'a, Result<(), ReplicationError>>;
}

pub struct RustBlobTransferService {
    catalog: Arc<Catalog>,
    replication: Arc<ReplicationManager>,
    storage: Arc<dyn TapeStorage>,
    connection: Arc<dyn ConnectionService>,
}

impl RustBlobTransferService {
    pub fn new(
        catalog: Arc<Catalog>,
        replication: Arc<ReplicationManager>,
        storage: Arc<dyn TapeStorage>,
        connection: Arc<dyn ConnectionService>,
    ) -> Self {
        Self {
            catalog,
            replication,
            storage,
            connection,
        }
    }

    async fn main_node_peer(&self) -> Result<PairedPeer, ReplicationError> {
        let library_info = self.catalog.library_info().await?;
        let Some(peer) = self.catalog.known_peer(&library_info.main_node_id).await? else {
            return Err(ReplicationError::new(
                "No main node is paired yet. Connect this library to a main node first.",
            ));
        };
        paired_peer_from_known_peer(peer)
    }

    async fn available_main_node_peer(&self) -> Result<PairedPeer, ReplicationError> {
        let peer = self.main_node_peer().await?;
        let snapshot = self.connection.probe(peer.clone()).await?;
        if matches!(snapshot.state, PeerConnectionState::Available) {
            Ok(peer)
        } else {
            let _ = self.catalog.reset_downloading_blobs_to_missing().await;
            Err(ReplicationError::new(
                "Main node is unavailable for download.",
            ))
        }
    }

    async fn mark_tracks_as_downloading(
        &self,
        track_ids: &[TrackId],
    ) -> Result<(), ReplicationError> {
        for track_id in track_ids {
            let Some(track) = self.catalog.track(track_id).await? else {
                continue;
            };

            if self
                .catalog
                .blob_entry(&track.blob_id)
                .await?
                .is_some_and(|entry| {
                    entry.status == BlobCacheStatus::Present
                        && entry.local_path.is_some_and(|path| path.exists())
                })
            {
                continue;
            }

            self.catalog
                .upsert_blob_entry(BlobCacheEntry {
                    blob_id: track.blob_id,
                    status: BlobCacheStatus::Downloading,
                    local_path: None,
                    size_bytes: Some(track.blob_size_bytes),
                })
                .await?;
        }

        Ok(())
    }
}

impl BlobTransferService for RustBlobTransferService {
    fn request_download<'a>(
        &'a self,
        request: BlobDownloadRequest,
    ) -> ReplicationFuture<'a, Result<BlobDownloadSummary, ReplicationError>> {
        Box::pin(async move {
            if request.track_ids.is_empty() {
                return Ok(empty_download_summary());
            }
            if self.catalog.is_main_node().await? {
                return Err(ReplicationError::new(
                    "This device is the main node; tracks are expected to already be local here.",
                ));
            }

            let peer = self.available_main_node_peer().await?;
            self.mark_tracks_as_downloading(&request.track_ids).await?;
            let blob_root = self.storage.blob_root();
            self.replication
                .download_tracks(&self.catalog, &peer, request.track_ids, &blob_root)
                .await
        })
    }

    fn request_artwork_download<'a>(
        &'a self,
        request: ArtworkDownloadRequest,
    ) -> ReplicationFuture<'a, Result<BlobDownloadSummary, ReplicationError>> {
        Box::pin(async move {
            if request.track_ids.is_empty() || self.catalog.is_main_node().await? {
                return Ok(empty_download_summary());
            }

            let peer = self.available_main_node_peer().await?;
            let blob_root = self.storage.blob_root();
            self.replication
                .download_track_artwork(&self.catalog, &peer, request.track_ids, &blob_root)
                .await
        })
    }

    fn cancel_download<'a>(
        &'a self,
        operation_id: String,
    ) -> ReplicationFuture<'a, Result<(), ReplicationError>> {
        Box::pin(async move {
            Err(ReplicationError::new(format!(
                "download operation {operation_id} cannot be cancelled by the Rust blob transfer service yet"
            )))
        })
    }
}

fn paired_peer_from_known_peer(peer: KnownPeer) -> Result<PairedPeer, ReplicationError> {
    let replication_address = parse_peer_address(
        peer.last_replication_address.as_deref(),
        "replication",
        &peer.last_device_name,
    )?;
    let pairing_address = match peer.last_pairing_address.as_deref() {
        Some(address) => parse_peer_address(Some(address), "pairing", &peer.last_device_name)?,
        None => replication_address,
    };

    Ok(PairedPeer {
        node_id: peer.node_id,
        device_id: peer.device_id,
        device_name: peer.last_device_name,
        pairing_address,
        replication_address,
        library: None,
    })
}

fn parse_peer_address(
    address: Option<&str>,
    purpose: &str,
    device_name: &str,
) -> Result<SocketAddr, ReplicationError> {
    let Some(address) = address else {
        return Err(ReplicationError::new(format!(
            "No persisted {purpose} address is available for {device_name}.",
        )));
    };
    address.parse().map_err(|error| {
        ReplicationError::new(format!(
            "Persisted {purpose} address for {device_name} is invalid: {error}"
        ))
    })
}

fn empty_download_summary() -> BlobDownloadSummary {
    BlobDownloadSummary {
        tag_id: None,
        requested_tracks: 0,
        downloaded_tracks: 0,
        already_present_tracks: 0,
        missing_remote_blobs: 0,
    }
}

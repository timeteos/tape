use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use tape_core::{
    AlbumId, ArtistId, BlobId, DeviceId, NodeId, Tag, TagId, TrackId, TrackRegistration,
    TrackSource, VersionVector,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CatalogConfig {
    pub db_path: PathBuf,
    pub device_id: DeviceId,
    pub node_id: NodeId,
    pub device_name: String,
    pub library_name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LibraryInfo {
    pub library_id: String,
    pub library_name: String,
    pub main_node_id: NodeId,
    pub created_at_ms: i64,
    pub updated_at_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LocalDeviceInfo {
    pub device_id: DeviceId,
    pub node_id: NodeId,
    pub device_name: String,
    pub created_at_ms: i64,
    pub updated_at_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CatalogTrackRow {
    pub track_id: TrackId,
    pub blob_id: Option<BlobId>,
    pub blob_size_bytes: Option<u64>,
    pub title: String,
    pub artist_id: Option<ArtistId>,
    pub artist_name: String,
    pub album_id: Option<AlbumId>,
    pub album_title: Option<String>,
    pub tag_ids: Vec<TagId>,
    pub artwork_blob_id: Option<BlobId>,
    pub artwork_size_bytes: Option<u64>,
    pub artwork_path: Option<PathBuf>,
    pub duration_seconds: Option<u32>,
    pub local_path: Option<PathBuf>,
    pub blob_status: Option<BlobCacheStatus>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KnownDevice {
    pub device_id: DeviceId,
    pub node_id: NodeId,
    pub display_name: String,
    pub added_at_ms: i64,
    pub updated_at_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KnownPeer {
    pub node_id: NodeId,
    pub device_id: DeviceId,
    pub last_device_name: String,
    pub last_replication_address: Option<String>,
    pub last_pairing_address: Option<String>,
    pub last_seen_at_ms: Option<i64>,
    pub last_reachable_at_ms: Option<i64>,
    pub last_error: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApplyOutcome {
    Applied,
    Duplicate,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ApplySummary {
    pub applied: u32,
    pub duplicates: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ImportSummary {
    pub inserted_operations: u32,
    pub skipped_operations: u32,
    pub upserted_tracks: u32,
    pub upserted_tags: u32,
    pub upserted_albums: u32,
    pub upserted_artists: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AddTrack {
    pub track_id: TrackId,
    pub blob_id: BlobId,
    pub blob_size_bytes: u64,
    pub title: String,
    pub album_id: Option<AlbumId>,
    pub album_title: Option<String>,
    pub artist_id: ArtistId,
    pub artist_name: String,
    pub track_number: Option<u32>,
    pub disc_number: Option<u32>,
    pub release_year: Option<i32>,
    pub duration_seconds: Option<u32>,
    pub source: TrackSource,
}

impl From<TrackRegistration> for AddTrack {
    fn from(track: TrackRegistration) -> Self {
        Self {
            track_id: track.track_id,
            blob_id: track.blob_id,
            blob_size_bytes: track.blob_size_bytes,
            title: track.title,
            album_id: track.album_id,
            album_title: track.album_title,
            artist_id: track.artist_id,
            artist_name: track.artist_name,
            track_number: track.track_number,
            disc_number: track.disc_number,
            release_year: track.release_year,
            duration_seconds: track.duration_seconds,
            source: track.source,
        }
    }
}

impl From<AddTrack> for TrackRegistration {
    fn from(track: AddTrack) -> Self {
        Self {
            track_id: track.track_id,
            blob_id: track.blob_id,
            blob_size_bytes: track.blob_size_bytes,
            title: track.title,
            album_id: track.album_id,
            album_title: track.album_title,
            artist_id: track.artist_id,
            artist_name: track.artist_name,
            track_number: track.track_number,
            disc_number: track.disc_number,
            release_year: track.release_year,
            duration_seconds: track.duration_seconds,
            source: track.source,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlobMetadata {
    pub blob_id: BlobId,
    pub size_bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AddTag {
    pub tag_id: TagId,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TagUsage {
    pub tag: Tag,
    pub last_used: u64,
    pub track_count: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum BlobCacheStatus {
    Missing,
    Downloading,
    Present,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BlobCacheEntry {
    pub blob_id: BlobId,
    pub status: BlobCacheStatus,
    pub local_path: Option<PathBuf>,
    pub size_bytes: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct PeerReplicationState {
    pub peer_node_id: NodeId,
    pub last_known_remote_clock: VersionVector,
    pub last_sent_clock: VersionVector,
    pub last_sync_started_at_unix_ms: Option<i64>,
    pub last_sync_finished_at_unix_ms: Option<i64>,
    pub last_error: Option<String>,
}

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use tape_core::ops::{DeviceId, DeviceKey};
use tape_core::{AlbumId, ArtistId, BlobId, TagId, TrackId};

/// What a new catalog is created with ([`crate::Catalog::create`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CatalogConfig {
    pub db_path: PathBuf,
    /// This device's id in the library, drawn for this membership; kept by
    /// the catalog from then on.
    pub device_id: DeviceId,
    pub device_name: String,
    pub library_id: String,
    pub library_name: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LibraryInfo {
    pub library_id: String,
    pub library_name: String,
    pub created_at_ms: i64,
}

/// A member of the library: a device that may sync it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Device {
    pub id: DeviceId,
    pub key: DeviceKey,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalDeviceInfo {
    pub device_id: DeviceId,
    pub device_name: String,
}

/// Every replicated field of a track, plus its local ids and tags.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Track {
    pub id: TrackId,
    pub blob_id: BlobId,
    pub size_bytes: u64,
    pub duration_seconds: Option<u32>,
    pub title: String,
    pub artist_id: ArtistId,
    pub artist: String,
    pub album_id: Option<AlbumId>,
    pub album: Option<String>,
    pub album_artist: Option<String>,
    pub track_number: Option<u32>,
    pub disc_number: Option<u32>,
    pub year: Option<u32>,
    pub cover_art: Option<BlobId>,
    pub cover_art_size_bytes: Option<u64>,
    pub listen_count: u64,
    pub listening_seconds: u64,
    pub tags: Vec<TagId>,
}

/// A track as a list row shows it, with what this device knows about its
/// files.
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tag {
    pub id: TagId,
    /// The name as written by the user.
    pub name: String,
    /// What to show: `name`, or `name - 1` when an older tag has the same
    /// name (docs/operations.md).
    pub display_name: String,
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
    Present,
}

/// Which file this device has for a blob. Local, not replicated; moves to
/// the device storage (ADR 0003).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BlobCacheEntry {
    pub blob_id: BlobId,
    pub status: BlobCacheStatus,
    pub local_path: Option<PathBuf>,
    pub size_bytes: Option<u64>,
}

/// What a file is to a track.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FileRole {
    Audio,
    Cover,
}

/// A file of the library this device does not have.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MissingFile {
    pub blob_id: BlobId,
    pub role: FileRole,
    pub size_bytes: u64,
}

//! The operation model the catalog still uses.
//!
//! Replaced by [`crate::ops`], which implements `docs/operations.md`. This
//! module is deleted when the catalog's SQL projection is rewritten on top of
//! `ops`; do not use it in new code.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::{AlbumId, ArtistId, BlobId, DeviceId, NodeId, TagId, TrackId};

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct OpId {
    pub device_id: DeviceId,
    pub sequence: u64,
}

impl OpId {
    pub fn new(device_id: impl Into<DeviceId>, sequence: u64) -> Self {
        Self {
            device_id: device_id.into(),
            sequence,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct VersionVector {
    pub by_device: BTreeMap<DeviceId, u64>,
}

impl VersionVector {
    pub fn observe(&mut self, op_id: &OpId) {
        let entry = self.by_device.entry(op_id.device_id.clone()).or_default();
        *entry = (*entry).max(op_id.sequence);
    }

    pub fn contains(&self, op_id: &OpId) -> bool {
        self.by_device
            .get(&op_id.device_id)
            .is_some_and(|known| *known >= op_id.sequence)
    }

    pub fn dominates(&self, other: &Self) -> bool {
        other
            .by_device
            .iter()
            .all(|(device_id, sequence)| self.by_device.get(device_id).unwrap_or(&0) >= sequence)
    }

    pub fn merge(&mut self, other: &Self) {
        for (device_id, sequence) in &other.by_device {
            let entry = self.by_device.entry(device_id.clone()).or_default();
            *entry = (*entry).max(*sequence);
        }
    }

    pub fn missing_from(&self, required: &Self) -> Self {
        let mut missing = Self::default();

        for (device_id, required_sequence) in &required.by_device {
            let current_sequence = self.by_device.get(device_id).copied().unwrap_or_default();
            if current_sequence < *required_sequence {
                missing
                    .by_device
                    .insert(device_id.clone(), required_sequence - current_sequence);
            }
        }

        missing
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub struct Tag {
    pub id: TagId,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct TrackRegistration {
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

impl TrackRegistration {
    pub fn minimal(
        track_id: impl Into<TrackId>,
        blob_id: impl Into<BlobId>,
        blob_size_bytes: u64,
        title: impl Into<String>,
        artist_id: impl Into<ArtistId>,
        artist_name: impl Into<String>,
        source: TrackSource,
    ) -> Self {
        Self {
            track_id: track_id.into(),
            blob_id: blob_id.into(),
            blob_size_bytes,
            title: title.into(),
            album_id: None,
            album_title: None,
            artist_id: artist_id.into(),
            artist_name: artist_name.into(),
            track_number: None,
            disc_number: None,
            release_year: None,
            duration_seconds: None,
            source,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum TrackSource {
    LocalFile {
        path: PathBuf,
    },
    CachedBlob {
        blob_id: BlobId,
    },
    RemoteBlob {
        blob_id: BlobId,
        node: NodeId,
    },
    #[default]
    Missing,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Track {
    pub id: TrackId,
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
    pub tags: Vec<TagId>,
    pub source: TrackSource,
    pub cover_art: Option<BlobId>,
    pub cover_art_size_bytes: Option<u64>,
    pub listen_count: u64,
    pub listening_seconds: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum OperationKind {
    RegisterTag {
        tag: Tag,
    },
    RegisterTrack {
        track: TrackRegistration,
    },
    AddTagToTrack {
        track_id: TrackId,
        tag_id: TagId,
    },
    RemoveTagFromTrack {
        track_id: TrackId,
        tag_id: TagId,
        removed_adds: BTreeSet<OpId>,
    },
    RenameTag {
        tag_id: TagId,
        new_name: String,
    },
    DeleteTag {
        tag_id: TagId,
    },
    RecordListen {
        track_id: TrackId,
        count: u64,
    },
    RecordListeningTime {
        track_id: TrackId,
        seconds: u64,
    },
    UpdateTrackMetadata {
        track_id: TrackId,
        title: Option<String>,
    },
    SetCoverArt {
        track_id: TrackId,
        blob_id: BlobId,
        size_bytes: u64,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Operation {
    pub id: OpId,
    pub basis: VersionVector,
    pub kind: OperationKind,
}

impl Operation {
    pub fn validate(&self) -> Result<(), CatalogError> {
        if self.id.sequence == 0 {
            return Err(CatalogError::InvalidOperation(
                "operation sequence must start at 1".to_owned(),
            ));
        }

        if self.basis.contains(&self.id) {
            return Err(CatalogError::InvalidOperation(
                "operation basis cannot already contain the operation id".to_owned(),
            ));
        }

        if let OperationKind::RemoveTagFromTrack { removed_adds, .. } = &self.kind {
            for removed_add in removed_adds {
                if !self.basis.contains(removed_add) {
                    return Err(CatalogError::InvalidOperation(
                        "remove_tag operation must cite removed add operations in its basis"
                            .to_owned(),
                    ));
                }
            }
        }

        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CatalogError {
    InvalidOperation(String),
    MissingDependencies {
        operation_id: OpId,
        missing: VersionVector,
    },
    UnknownTrack(TrackId),
    UnknownTag(TagId),
}

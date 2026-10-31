pub mod album;
pub mod artist;
pub mod feistel;
pub mod query;
pub mod tracklist;

pub use album::{Album, AlbumGroup, AlbumSort};
pub use artist::{Artist, ArtistSort};
pub use query::{
    AlbumGroupQuery, AlbumQuery, ArtistQuery, TagQuery, TrackFilter, TrackQuery, TrackSort,
    TrackSortOrder,
};

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

// use crate::tracklist::Track;

use serde::{Deserialize, Serialize};

macro_rules! string_id {
    ($name:ident) => {
        #[derive(
            Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize,
        )]
        #[serde(transparent)]
        pub struct $name(pub String);

        impl From<&str> for $name {
            fn from(value: &str) -> Self {
                Self(value.to_owned())
            }
        }

        impl From<String> for $name {
            fn from(value: String) -> Self {
                Self(value)
            }
        }

        impl From<&$name> for $name {
            fn from(value: &$name) -> Self {
                value.clone()
            }
        }
    };
}

string_id!(DeviceId);
string_id!(NodeId);
string_id!(PeerId);
string_id!(TrackId);
string_id!(AlbumId);
string_id!(ArtistId);
string_id!(TagId);
string_id!(BlobId);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StorageFileMetadata {
    pub len: u64,
    pub readonly: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportReadyDatabase {
    pub incoming_path: PathBuf,
    pub import_path: PathBuf,
    pub metadata: Option<StorageFileMetadata>,
}

impl ImportReadyDatabase {
    pub fn describe(&self) -> String {
        let metadata = self
            .metadata
            .as_ref()
            .map(|metadata| format!("len={} readonly={}", metadata.len, metadata.readonly))
            .unwrap_or_else(|| "metadata=unavailable".to_owned());
        format!(
            "incoming={} import={} {metadata}",
            self.incoming_path.display(),
            self.import_path.display()
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PeerConnectionState {
    Unknown,
    Connecting,
    Available,
    Offline,
    Degraded,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PeerConnectionSnapshot {
    pub peer_id: PeerId,
    pub node_id: NodeId,
    pub device_name: String,
    pub state: PeerConnectionState,
    pub last_checked_at_unix_ms: Option<i64>,
    pub last_success_at_unix_ms: Option<i64>,
    pub last_error: Option<String>,
}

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

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct CatalogSnapshot {
    pub tracks: Vec<Track>,
    pub tags: Vec<Tag>,
    pub albums: Vec<Album>,
    pub artists: Vec<Artist>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct DeviceCounter {
    pub by_device: BTreeMap<DeviceId, u64>,
}

impl DeviceCounter {
    pub fn increment(&mut self, device_id: DeviceId, amount: u64) {
        *self.by_device.entry(device_id).or_default() += amount;
    }

    pub fn total(&self) -> u64 {
        self.by_device.values().copied().sum()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct TrackListeningStats {
    pub listen_count: DeviceCounter,
    pub listening_seconds: DeviceCounter,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ObservedTagSet {
    pub additions: BTreeMap<TagId, BTreeSet<OpId>>,
    pub removals: BTreeMap<TagId, BTreeSet<OpId>>,
}

impl ObservedTagSet {
    pub fn add(&mut self, tag_id: TagId, add_op: OpId) {
        self.additions.entry(tag_id).or_default().insert(add_op);
    }

    pub fn remove(&mut self, tag_id: &TagId, removed_adds: &BTreeSet<OpId>) {
        if removed_adds.is_empty() {
            return;
        }

        self.removals
            .entry(tag_id.clone())
            .or_default()
            .extend(removed_adds.iter().cloned());
    }

    pub fn observed_adds(&self, tag_id: &TagId) -> BTreeSet<OpId> {
        self.live_adds(tag_id)
    }

    pub fn live_adds(&self, tag_id: &TagId) -> BTreeSet<OpId> {
        let additions = self.additions.get(tag_id).cloned().unwrap_or_default();
        let removals = self.removals.get(tag_id).cloned().unwrap_or_default();
        additions.difference(&removals).cloned().collect()
    }

    pub fn live_tags(&self) -> Vec<TagId> {
        self.additions
            .keys()
            .filter(|tag_id| !self.live_adds(tag_id).is_empty())
            .cloned()
            .collect()
    }

    pub fn delete_tag(&mut self, tag_id: &TagId) {
        self.additions.remove(tag_id);
        self.removals.remove(tag_id);
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrackRecord {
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
    pub source: TrackSource,
    pub cover_art: Option<BlobId>,
    pub cover_art_size_bytes: Option<u64>,
    pub tags: ObservedTagSet,
    pub listening_stats: TrackListeningStats,
}

impl TrackRecord {
    pub fn into_track(self) -> Track {
        Track {
            id: self.id,
            blob_id: self.blob_id,
            blob_size_bytes: self.blob_size_bytes,
            title: self.title,
            album_id: self.album_id,
            album_title: self.album_title,
            artist_id: self.artist_id,
            artist_name: self.artist_name,
            track_number: self.track_number,
            disc_number: self.disc_number,
            release_year: self.release_year,
            duration_seconds: self.duration_seconds,
            tags: self.tags.live_tags(),
            source: self.source,
            cover_art: self.cover_art,
            cover_art_size_bytes: self.cover_art_size_bytes,
            listen_count: self.listening_stats.listen_count.total(),
            listening_seconds: self.listening_stats.listening_seconds.total(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct CatalogState {
    pub clock: VersionVector,
    pub tracks: BTreeMap<TrackId, TrackRecord>,
    pub tags: BTreeMap<TagId, Tag>,
}

impl CatalogState {
    pub fn apply(&mut self, operation: &Operation) -> Result<ApplyResult, CatalogError> {
        operation.validate()?;

        if self.clock.contains(&operation.id) {
            return Ok(ApplyResult::Duplicate);
        }

        if !self.clock.dominates(&operation.basis) {
            return Err(CatalogError::MissingDependencies {
                operation_id: operation.id.clone(),
                missing: self.clock.missing_from(&operation.basis),
            });
        }

        match &operation.kind {
            OperationKind::RegisterTag { tag } => {
                self.tags.insert(tag.id.clone(), tag.clone());
            }
            OperationKind::RegisterTrack { track } => {
                self.tracks.insert(
                    track.track_id.clone(),
                    TrackRecord {
                        id: track.track_id.clone(),
                        blob_id: track.blob_id.clone(),
                        blob_size_bytes: track.blob_size_bytes,
                        title: track.title.clone(),
                        album_id: track.album_id.clone(),
                        album_title: track.album_title.clone(),
                        artist_id: track.artist_id.clone(),
                        artist_name: track.artist_name.clone(),
                        track_number: track.track_number,
                        disc_number: track.disc_number,
                        release_year: track.release_year,
                        duration_seconds: track.duration_seconds,
                        source: track.source.clone(),
                        cover_art: None,
                        cover_art_size_bytes: None,
                        tags: ObservedTagSet::default(),
                        listening_stats: TrackListeningStats::default(),
                    },
                );
            }
            OperationKind::AddTagToTrack { track_id, tag_id } => {
                self.require_tag(tag_id)?;
                self.require_track(track_id)?
                    .tags
                    .add(tag_id.clone(), operation.id.clone());
            }
            OperationKind::RemoveTagFromTrack {
                track_id,
                tag_id,
                removed_adds,
            } => {
                let track = self.require_track(track_id)?;
                track.tags.remove(tag_id, removed_adds);
            }
            OperationKind::RenameTag { tag_id, new_name } => {
                self.require_tag(tag_id)?.name = new_name.clone();
            }
            OperationKind::DeleteTag { tag_id } => {
                self.require_tag(tag_id)?;
                self.tags.remove(tag_id);
                for track in self.tracks.values_mut() {
                    track.tags.delete_tag(tag_id);
                }
            }
            OperationKind::RecordListen { track_id, count } => {
                self.require_track(track_id)?
                    .listening_stats
                    .listen_count
                    .increment(operation.id.device_id.clone(), *count);
            }
            OperationKind::RecordListeningTime { track_id, seconds } => {
                self.require_track(track_id)?
                    .listening_stats
                    .listening_seconds
                    .increment(operation.id.device_id.clone(), *seconds);
            }
            OperationKind::UpdateTrackMetadata { track_id, title } => {
                if let Some(new_title) = title {
                    self.require_track(track_id)?.title = new_title.clone();
                }
            }
            OperationKind::SetCoverArt {
                track_id,
                blob_id,
                size_bytes,
            } => {
                let track = self.require_track(track_id)?;
                track.cover_art = Some(blob_id.clone());
                track.cover_art_size_bytes = Some(*size_bytes);
            }
        }

        self.clock.observe(&operation.id);
        Ok(ApplyResult::Applied)
    }

    pub fn snapshot(&self) -> CatalogSnapshot {
        CatalogSnapshot {
            tracks: self
                .tracks
                .values()
                .cloned()
                .map(TrackRecord::into_track)
                .collect(),
            tags: self.tags.values().cloned().collect(),
            albums: Vec::new(),
            artists: Vec::new(),
        }
    }

    pub fn observed_tag_adds(
        &self,
        track_id: &TrackId,
        tag_id: &TagId,
    ) -> Result<BTreeSet<OpId>, CatalogError> {
        Ok(self.require_track_ref(track_id)?.tags.observed_adds(tag_id))
    }

    fn require_track(&mut self, track_id: &TrackId) -> Result<&mut TrackRecord, CatalogError> {
        self.tracks
            .get_mut(track_id)
            .ok_or_else(|| CatalogError::UnknownTrack(track_id.clone()))
    }

    fn require_track_ref(&self, track_id: &TrackId) -> Result<&TrackRecord, CatalogError> {
        self.tracks
            .get(track_id)
            .ok_or_else(|| CatalogError::UnknownTrack(track_id.clone()))
    }

    fn require_tag(&mut self, tag_id: &TagId) -> Result<&mut Tag, CatalogError> {
        self.tags
            .get_mut(tag_id)
            .ok_or_else(|| CatalogError::UnknownTag(tag_id.clone()))
    }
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
pub enum MergePolicy {
    OrSet,
    CounterPerDevice,
    ExplicitFieldPolicy,
    LocalOnly,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ApplyResult {
    Applied,
    Duplicate,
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

#[cfg(test)]
mod tests {
    use super::*;

    fn op(device: &str, sequence: u64, basis: VersionVector, kind: OperationKind) -> Operation {
        Operation {
            id: OpId::new(device, sequence),
            basis,
            kind,
        }
    }

    fn register_track(state: &mut CatalogState) -> Operation {
        let operation = op(
            "desktop",
            1,
            VersionVector::default(),
            OperationKind::RegisterTrack {
                track: TrackRegistration::minimal(
                    "track-1",
                    "blob-1",
                    1,
                    "Track",
                    "artist-1",
                    "Artist 1",
                    TrackSource::Missing,
                ),
            },
        );
        state.apply(&operation).unwrap();
        operation
    }

    #[test]
    fn remove_tag_only_tombstones_observed_adds() {
        let mut first = CatalogState::default();
        let register = register_track(&mut first);

        let add_tag = op(
            "desktop",
            2,
            {
                let mut basis = VersionVector::default();
                basis.observe(&register.id);
                basis
            },
            OperationKind::RegisterTag {
                tag: Tag {
                    id: TagId::from("tag-favorite"),
                    name: "favorite".to_owned(),
                },
            },
        );
        first.apply(&add_tag).unwrap();

        let add_on_phone = op(
            "phone",
            1,
            {
                let mut basis = VersionVector::default();
                basis.observe(&register.id);
                basis.observe(&add_tag.id);
                basis
            },
            OperationKind::AddTagToTrack {
                track_id: TrackId::from("track-1"),
                tag_id: TagId::from("tag-favorite"),
            },
        );
        first.apply(&add_on_phone).unwrap();

        let removed_adds = first
            .observed_tag_adds(&TrackId::from("track-1"), &TagId::from("tag-favorite"))
            .unwrap();

        let remove_on_phone = op(
            "phone",
            2,
            {
                let mut basis = VersionVector::default();
                basis.observe(&register.id);
                basis.observe(&add_tag.id);
                basis.observe(&add_on_phone.id);
                basis
            },
            OperationKind::RemoveTagFromTrack {
                track_id: TrackId::from("track-1"),
                tag_id: TagId::from("tag-favorite"),
                removed_adds,
            },
        );
        first.apply(&remove_on_phone).unwrap();

        let add_later_elsewhere = op(
            "laptop",
            1,
            {
                let mut basis = VersionVector::default();
                basis.observe(&register.id);
                basis.observe(&add_tag.id);
                basis
            },
            OperationKind::AddTagToTrack {
                track_id: TrackId::from("track-1"),
                tag_id: TagId::from("tag-favorite"),
            },
        );
        first.apply(&add_later_elsewhere).unwrap();

        let snapshot = first.snapshot();
        assert_eq!(snapshot.tracks[0].tags, vec![TagId::from("tag-favorite")]);
    }

    #[test]
    fn delete_tag_removes_tag_and_track_memberships() {
        let mut state = CatalogState::default();
        let register = register_track(&mut state);

        let register_tag = op(
            "desktop",
            2,
            {
                let mut basis = VersionVector::default();
                basis.observe(&register.id);
                basis
            },
            OperationKind::RegisterTag {
                tag: Tag {
                    id: TagId::from("tag-old"),
                    name: "old".to_owned(),
                },
            },
        );
        state.apply(&register_tag).unwrap();

        let add_tag = op(
            "desktop",
            3,
            {
                let mut basis = VersionVector::default();
                basis.observe(&register.id);
                basis.observe(&register_tag.id);
                basis
            },
            OperationKind::AddTagToTrack {
                track_id: TrackId::from("track-1"),
                tag_id: TagId::from("tag-old"),
            },
        );
        state.apply(&add_tag).unwrap();

        let delete_tag = op(
            "desktop",
            4,
            {
                let mut basis = VersionVector::default();
                basis.observe(&register.id);
                basis.observe(&register_tag.id);
                basis.observe(&add_tag.id);
                basis
            },
            OperationKind::DeleteTag {
                tag_id: TagId::from("tag-old"),
            },
        );
        state.apply(&delete_tag).unwrap();

        let snapshot = state.snapshot();
        assert!(snapshot.tags.is_empty());
        assert!(snapshot.tracks[0].tags.is_empty());
    }

    #[test]
    fn counters_aggregate_per_device() {
        let mut state = CatalogState::default();
        let register = register_track(&mut state);

        let op1 = op(
            "phone",
            1,
            {
                let mut basis = VersionVector::default();
                basis.observe(&register.id);
                basis
            },
            OperationKind::RecordListen {
                track_id: TrackId::from("track-1"),
                count: 1,
            },
        );
        let op2 = op(
            "desktop",
            2,
            {
                let mut basis = VersionVector::default();
                basis.observe(&register.id);
                basis
            },
            OperationKind::RecordListeningTime {
                track_id: TrackId::from("track-1"),
                seconds: 180,
            },
        );
        let op3 = op(
            "desktop",
            3,
            {
                let mut basis = VersionVector::default();
                basis.observe(&register.id);
                basis.observe(&op2.id);
                basis
            },
            OperationKind::RecordListen {
                track_id: TrackId::from("track-1"),
                count: 2,
            },
        );

        state.apply(&op1).unwrap();
        state.apply(&op2).unwrap();
        state.apply(&op3).unwrap();

        let track = &state.snapshot().tracks[0];
        assert_eq!(track.listen_count, 3);
        assert_eq!(track.listening_seconds, 180);
    }

    #[test]
    fn missing_dependencies_are_rejected() {
        let mut state = CatalogState::default();
        let operation = op(
            "phone",
            1,
            {
                let mut basis = VersionVector::default();
                basis.observe(&OpId::new("desktop", 1));
                basis
            },
            OperationKind::RegisterTag {
                tag: Tag {
                    id: TagId::from("tag-1"),
                    name: "favorite".to_owned(),
                },
            },
        );

        let error = state.apply(&operation).unwrap_err();
        assert_eq!(
            error,
            CatalogError::MissingDependencies {
                operation_id: operation.id,
                missing: VersionVector {
                    by_device: BTreeMap::from([(DeviceId::from("desktop"), 1)]),
                },
            }
        );
    }
}

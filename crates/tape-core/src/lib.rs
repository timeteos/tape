use std::path::PathBuf;

#[derive(Debug, Clone, PartialEq, Eq, Hash, Default)]
pub struct DeviceId(pub String);

#[derive(Debug, Clone, PartialEq, Eq, Hash, Default)]
pub struct NodeId(pub String);

#[derive(Debug, Clone, PartialEq, Eq, Hash, Default)]
pub struct TrackId(pub String);

#[derive(Debug, Clone, PartialEq, Eq, Hash, Default)]
pub struct AlbumId(pub String);

#[derive(Debug, Clone, PartialEq, Eq, Hash, Default)]
pub struct ArtistId(pub String);

#[derive(Debug, Clone, PartialEq, Eq, Hash, Default)]
pub struct TagId(pub String);

#[derive(Debug, Clone, PartialEq, Eq, Hash, Default)]
pub struct BlobId(pub String);

#[derive(Debug, Clone, PartialEq, Eq, Hash, Default)]
pub struct OpId(pub String);

#[derive(Debug, Clone, PartialEq, Eq, Hash, Default)]
pub struct Tag {
    pub id: TagId,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Default)]
pub enum TrackSource {
    LocalFile { path: PathBuf },
    CachedBlob { blob_id: BlobId },
    RemoteBlob { blob_id: BlobId, node: NodeId },
    #[default]
    Missing,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Default)]
pub struct Track {
    pub id: TrackId,
    pub title: String,
    pub album_id: Option<AlbumId>,
    pub artist_id: ArtistId,
    pub tags: Vec<TagId>,
    pub source: TrackSource,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CatalogSnapshot {
    pub tracks: Vec<Track>,
    pub tags: Vec<Tag>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OperationKind {
    AddTagToTrack { track_id: TrackId, tag_id: TagId },
    RemoveTagFromTrack { track_id: TrackId, tag_id: TagId },
    RenameTag { tag_id: TagId, new_name: String },
    MergeTags { source_tag_id: TagId, target_tag_id: TagId },
    RecordListen { track_id: TrackId },
    RecordListeningTime { track_id: TrackId, seconds: u64 },
    UpdateTrackMetadata { track_id: TrackId, title: Option<String> },
    SetCoverArt { track_id: TrackId, blob_id: BlobId },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Operation {
    pub id: OpId,
    pub device_id: DeviceId,
    pub kind: OperationKind,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MergePolicy {
    AddWinsSet,
    OrSet,
    CounterPerDevice,
    LastWriterWins,
    ConflictVisible,
    LocalOnly,
}


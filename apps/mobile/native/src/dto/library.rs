use serde::{Deserialize, Serialize};
use tape_app::{
    AlbumRowViewModel, AlbumSortKey, AlbumViewModel, ArtistRowViewModel, ArtistViewModel,
    CatalogViewModel, CollectionAvailability, CollectionState, FileStatus, LibraryInfoViewModel,
    SortOrder, StatusViewModel, TrackRowViewModel, TrackSortKey, TracklistViewModel,
};

use crate::MobileBridgeResult;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LibraryGroupByDto {
    Track,
    Album,
    Artist,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryGroupOptionDto {
    pub kind: LibraryGroupByDto,
    pub selected: bool,
    pub label: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryHeaderDto {
    pub groups: Vec<LibraryGroupOptionDto>,
    pub duration_seconds: u64,
    pub downloaded_bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum LibraryDataDto {
    Empty {},
    Error { title: String, message: String },
    Track(TrackDataDto),
    Album(AlbumDataDto),
    AlbumDetail(AlbumDetailDto),
    Artist(ArtistDataDto),
    ArtistDetail(ArtistDetailDto),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryViewDto {
    pub header: LibraryHeaderDto,
    pub selected_track_id: Option<String>,
    pub data: LibraryDataDto,
}

/// A track's audio file on this device: `tape_app::FileStatus`, the same
/// vocabulary as the desktop's.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FileStatusDto {
    Local,
    /// Queued or running: the downloads' `running` has its bytes once it runs.
    Downloading,
    /// Its download failed in this session (`TrackRowDto::failure` says why).
    Failed,
    Remote,
    Missing,
}

/// A collection's audio files (`tape_app::CollectionFiles`), counted per
/// track.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CollectionFilesDto {
    pub tracks: u32,
    pub local: u32,
    pub downloading: u32,
    pub bytes: u64,
    pub local_bytes: u64,
    pub all_here: bool,
    pub download_state: CollectionStateDto,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    tag = "kind"
)]
pub enum CollectionStateDto {
    #[default]
    Empty,
    Partial {
        missing_tracks: u32,
        missing_bytes: u64,
    },
    Downloading,
    AllHere,
}

impl From<tape_app::CollectionFiles> for CollectionFilesDto {
    fn from(value: tape_app::CollectionFiles) -> Self {
        Self {
            tracks: value.tracks,
            local: value.local,
            downloading: value.downloading,
            bytes: value.bytes,
            local_bytes: value.local_bytes,
            all_here: value.all_here(),
            download_state: match value.download_state() {
                CollectionState::Empty => CollectionStateDto::Empty,
                CollectionState::Partial {
                    missing_tracks,
                    missing_bytes,
                } => CollectionStateDto::Partial {
                    missing_tracks,
                    missing_bytes,
                },
                CollectionState::Downloading => CollectionStateDto::Downloading,
                CollectionState::AllHere => CollectionStateDto::AllHere,
            },
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TrackSortAttributeDto {
    Title,
    Album,
    Artist,
    Year,
    Duration,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrackRowDto {
    pub id: String,
    pub title: String,
    pub album: String,
    pub artist: String,
    pub artwork_path: Option<String>,
    pub duration_label: String,
    /// The audio file: the downloads' `running` is keyed by it.
    pub blob: Option<String>,
    pub file: FileStatusDto,
    /// Why its download failed, when `file` is `failed`.
    pub failure: Option<String>,
    /// The other members that reported having the file (`DeviceDto::id`).
    pub reported_on: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrackDataDto {
    pub total_count: u32,
    pub visible_start: u32,
    pub visible_end: u32,
    pub rows: Vec<TrackRowDto>,
    pub sort_attribute: TrackSortAttributeDto,
    pub sort_ascending: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AlbumSortAttributeDto {
    Title,
    Artist,
    Year,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AlbumRowDto {
    pub album_id: String,
    pub album_title: String,
    pub artist_name: String,
    pub artwork_path: Option<String>,
    /// All its tracks'.
    pub files: CollectionFilesDto,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AlbumDataDto {
    pub total_count: u32,
    pub visible_start: u32,
    pub visible_end: u32,
    pub rows: Vec<AlbumRowDto>,
    pub sort_attribute: AlbumSortAttributeDto,
    pub sort_ascending: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AlbumDetailDto {
    pub album_id: Option<String>,
    pub album: Option<AlbumRowDto>,
    pub tracks: Vec<TrackRowDto>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArtistRowDto {
    pub artist_id: String,
    pub artist_name: String,
    pub album_count: u32,
    /// The tracks it is the artist of.
    pub files: CollectionFilesDto,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArtistDataDto {
    pub total_count: u32,
    pub visible_start: u32,
    pub visible_end: u32,
    pub rows: Vec<ArtistRowDto>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArtistAlbumDto {
    pub album: AlbumRowDto,
    pub tracks: Vec<TrackRowDto>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArtistSectionDto {
    pub albums: Vec<ArtistAlbumDto>,
    pub loose_tracks: Vec<TrackRowDto>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArtistDetailDto {
    pub artist_id: Option<String>,
    pub artist: Option<ArtistRowDto>,
    pub sections: ArtistSectionDto,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StatusDto {
    pub last_error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryInfoDto {
    pub device_name: String,
    pub device_id: String,
    pub library_name: String,
    pub database_path: String,
    pub files_path: String,
    pub devices: Vec<DeviceDto>,
    /// The pairing code to show while an invitation is open.
    pub invitation_code: Option<String>,
    pub devices_message: Option<String>,
}

/// `tape_app::DownloadsViewModel`: published a few times a second at most,
/// on its own so that progress does not send anything else again.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadsDto {
    /// Files remain, or failures not dismissed: the top bars show the button.
    pub active: bool,
    pub remaining: usize,
    pub remaining_bytes: u64,
    pub done: usize,
    pub done_bytes: u64,
    pub running: Vec<RunningFileDto>,
    pub failures: Vec<FailedFileDto>,
    /// Why nothing downloads any more (a full disk).
    pub paused: Option<String>,
    /// About the last request or removal.
    pub message: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunningFileDto {
    pub blob: String,
    pub title: String,
    pub received: u64,
    pub size: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FailedFileDto {
    pub blob: String,
    pub title: String,
    pub reason: String,
}

impl From<tape_app::DownloadsViewModel> for DownloadsDto {
    fn from(value: tape_app::DownloadsViewModel) -> Self {
        Self {
            active: value.active,
            remaining: value.remaining,
            remaining_bytes: value.remaining_bytes,
            done: value.done,
            done_bytes: value.done_bytes,
            running: (value.running.into_iter())
                .map(|file| RunningFileDto {
                    blob: file.blob.to_text(),
                    title: file.title,
                    received: file.received,
                    size: file.size,
                })
                .collect(),
            failures: (value.failures.into_iter())
                .map(|file| FailedFileDto {
                    blob: file.blob.to_text(),
                    title: file.title,
                    reason: file.reason,
                })
                .collect(),
            paused: value.paused,
            message: value.message,
        }
    }
}

/// `TapeApp::plan_download`: what downloading a scope would fetch.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadPlanDto {
    pub tracks: u32,
    pub bytes: u64,
    pub free_bytes: Option<u64>,
}

impl From<tape_app::DownloadPlan> for DownloadPlanDto {
    fn from(value: tape_app::DownloadPlan) -> Self {
        Self {
            tracks: value.tracks,
            bytes: value.bytes,
            free_bytes: value.free_bytes,
        }
    }
}

/// `TapeApp::plan_removal`: what removing a scope's files would delete.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemovalPlanDto {
    pub tracks: u32,
    pub bytes: u64,
    /// Files no other member reported having: deleted all the same.
    pub last_copies: u32,
    /// The track playing, kept, if it is in the scope.
    pub playing: Option<String>,
}

impl From<tape_app::RemovalPlan> for RemovalPlanDto {
    fn from(value: tape_app::RemovalPlan) -> Self {
        Self {
            tracks: value.tracks,
            bytes: value.bytes,
            last_copies: value.last_copies,
            playing: value.playing.map(|track| track.0),
        }
    }
}

/// `TapeApp::storage`: what is on this device, to free space.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StorageDto {
    pub library: CollectionFilesDto,
    pub free_bytes: Option<u64>,
    pub total_bytes: Option<u64>,
    /// The largest first.
    pub collections: Vec<StoredCollectionDto>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StoredCollectionDto {
    pub id: String,
    pub name: String,
    pub files: CollectionFilesDto,
}

impl From<tape_app::StorageViewModel> for StorageDto {
    fn from(value: tape_app::StorageViewModel) -> Self {
        Self {
            library: value.library.into(),
            free_bytes: value.free_bytes,
            total_bytes: value.total_bytes,
            collections: (value.collections.into_iter())
                .map(|collection| StoredCollectionDto {
                    id: collection.id,
                    name: collection.name,
                    files: collection.files.into(),
                })
                .collect(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceDto {
    pub id: String,
    pub name: String,
    pub this_device: bool,
    pub sync: DeviceSyncDto,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceSyncDto {
    /// A sync is running: operations received / to receive, sent / to
    /// send.
    pub progress: Option<SyncProgressDto>,
    pub last_synced_at_ms: Option<u64>,
    pub can_provide_files: bool,
    /// `unreachable`, `interrupted`, `libraryNotOpen`, `clockAhead` or
    /// `failed` (then `message` says why).
    pub problem: Option<String>,
    pub message: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncProgressDto {
    pub received: u64,
    pub to_receive: u64,
    pub sent: u64,
    pub to_send: u64,
}

impl From<tape_app::DeviceSyncViewModel> for DeviceSyncDto {
    fn from(sync: tape_app::DeviceSyncViewModel) -> Self {
        use tape_app::SyncProblem;
        let can_provide_files = sync.can_provide_files();
        let (problem, message) = match sync.problem {
            None => (None, None),
            Some(SyncProblem::Unreachable) => (Some("unreachable"), None),
            Some(SyncProblem::Interrupted) => (Some("interrupted"), None),
            Some(SyncProblem::LibraryNotOpen) => (Some("libraryNotOpen"), None),
            Some(SyncProblem::ClockAhead) => (Some("clockAhead"), None),
            Some(SyncProblem::Failed(message)) => (Some("failed"), Some(message)),
        };
        Self {
            progress: sync.progress.map(|progress| SyncProgressDto {
                received: progress.received,
                to_receive: progress.to_receive,
                sent: progress.sent,
                to_send: progress.to_send,
            }),
            last_synced_at_ms: sync.last_synced_at_ms,
            can_provide_files,
            problem: problem.map(str::to_owned),
            message,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TracklistEntryKindDto {
    Current,
    History,
    Manual,
    Generated,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TracklistPositionAtDto {
    History,
    Added,
    Generated,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TracklistPositionDto {
    pub at: TracklistPositionAtDto,
    pub index: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TracklistEntryDto {
    pub id: String,
    pub title: String,
    pub artist: String,
    pub kind: TracklistEntryKindDto,
    pub position: Option<TracklistPositionDto>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TracklistDto {
    pub replacement: Option<String>,
    pub total_count: u32,
    pub visible_start: u32,
    pub visible_end: u32,
    pub rows: Vec<TracklistEntryDto>,
}

fn range_bounds(range: std::ops::Range<usize>) -> MobileBridgeResult<(u32, u32)> {
    Ok((u32::try_from(range.start)?, u32::try_from(range.end)?))
}

impl TryFrom<CatalogViewModel> for LibraryViewDto {
    type Error = crate::MobileBridgeError;

    fn try_from(value: CatalogViewModel) -> MobileBridgeResult<Self> {
        let group = catalog_group(&value);
        let totals = value
            .listing()
            .map(|listing| listing.totals)
            .unwrap_or_default();
        let mut header = header_for(group);
        header.duration_seconds = totals.duration_seconds;
        header.downloaded_bytes = totals.downloaded_bytes;
        Ok(Self {
            header,
            selected_track_id: None,
            data: value.try_into()?,
        })
    }
}

impl TryFrom<CatalogViewModel> for LibraryDataDto {
    type Error = crate::MobileBridgeError;

    fn try_from(value: CatalogViewModel) -> MobileBridgeResult<Self> {
        Ok(match value {
            CatalogViewModel::Tracks(value) => Self::Track(value.try_into()?),
            CatalogViewModel::Albums(value) => Self::Album(value.try_into()?),
            CatalogViewModel::Album(value) => Self::AlbumDetail(value.try_into()?),
            CatalogViewModel::Artists(value) => Self::Artist(value.try_into()?),
            CatalogViewModel::Artist(value) => Self::ArtistDetail(value.try_into()?),
        })
    }
}

impl From<TrackRowViewModel> for TrackRowDto {
    fn from(value: TrackRowViewModel) -> Self {
        Self {
            id: value.id.0,
            title: value.title,
            album: value.album.unwrap_or_default(),
            artist: value.artist,
            artwork_path: value.artwork_path.map(|path| path.display().to_string()),
            duration_label: duration_label(value.duration_ms),
            blob: value.blob.map(|blob| blob.to_text()),
            failure: match &value.file {
                FileStatus::Failed(reason) => Some(reason.clone()),
                _ => None,
            },
            file: (&value.file).into(),
            reported_on: (value.reported_on.into_iter())
                .map(|holder| holder.device_id)
                .collect(),
        }
    }
}

impl From<&FileStatus> for FileStatusDto {
    fn from(value: &FileStatus) -> Self {
        match value {
            FileStatus::Local(_) => Self::Local,
            FileStatus::Downloading => Self::Downloading,
            FileStatus::Failed(_) => Self::Failed,
            FileStatus::Remote => Self::Remote,
            FileStatus::Missing => Self::Missing,
        }
    }
}

impl TryFrom<tape_app::TracksViewModel> for TrackDataDto {
    type Error = crate::MobileBridgeError;

    fn try_from(value: tape_app::TracksViewModel) -> MobileBridgeResult<Self> {
        let (visible_start, visible_end) = range_bounds(value.window.metadata.visible_range)?;
        let first_sort = value.sort[0];
        Ok(Self {
            total_count: u32::try_from(value.window.metadata.total_count)?,
            visible_start,
            visible_end,
            rows: value
                .window
                .rows
                .iter()
                .cloned()
                .map(TrackRowDto::from)
                .collect(),
            sort_attribute: first_sort.key.into(),
            sort_ascending: first_sort.order == SortOrder::Up,
        })
    }
}

impl From<TrackSortKey> for TrackSortAttributeDto {
    fn from(value: TrackSortKey) -> Self {
        match value {
            // The mobile app never sets it.
            TrackSortKey::TagOrder | TrackSortKey::Title => Self::Title,
            TrackSortKey::Artist => Self::Artist,
            TrackSortKey::Duration => Self::Duration,
            TrackSortKey::Year => Self::Year,
            TrackSortKey::Album | TrackSortKey::TrackNumber => Self::Album,
        }
    }
}

impl TryFrom<AlbumRowViewModel> for AlbumRowDto {
    type Error = crate::MobileBridgeError;

    fn try_from(value: AlbumRowViewModel) -> MobileBridgeResult<Self> {
        Ok(Self {
            album_id: value.id.0,
            album_title: value.title,
            artist_name: value.artist,
            artwork_path: value.artwork_path.map(|path| path.display().to_string()),
            files: value.files.into(),
        })
    }
}

impl TryFrom<tape_app::AlbumsViewModel> for AlbumDataDto {
    type Error = crate::MobileBridgeError;

    fn try_from(value: tape_app::AlbumsViewModel) -> MobileBridgeResult<Self> {
        let (visible_start, visible_end) = range_bounds(value.window.metadata.visible_range)?;
        let first_sort = value.sort[0];
        Ok(Self {
            total_count: u32::try_from(value.window.metadata.total_count)?,
            visible_start,
            visible_end,
            rows: value
                .window
                .rows
                .iter()
                .cloned()
                .map(AlbumRowDto::try_from)
                .collect::<Result<_, _>>()?,
            sort_attribute: first_sort.key.into(),
            sort_ascending: first_sort.order == SortOrder::Up,
        })
    }
}

impl From<AlbumSortKey> for AlbumSortAttributeDto {
    fn from(value: AlbumSortKey) -> Self {
        match value {
            AlbumSortKey::Artist => Self::Artist,
            AlbumSortKey::Title => Self::Title,
            AlbumSortKey::Year => Self::Year,
        }
    }
}

impl TryFrom<AlbumViewModel> for AlbumDetailDto {
    type Error = crate::MobileBridgeError;

    fn try_from(value: AlbumViewModel) -> MobileBridgeResult<Self> {
        let (album, tracks) = album_and_tracks(value);
        Ok(Self {
            album_id: Some(album.album_id.clone()),
            album: Some(album),
            tracks,
        })
    }
}

fn album_and_tracks(value: AlbumViewModel) -> (AlbumRowDto, Vec<TrackRowDto>) {
    let album = AlbumRowDto {
        album_id: value.id.0,
        album_title: value.name,
        artist_name: value.artist_name,
        artwork_path: value.artwork_path.map(|path| path.display().to_string()),
        files: value.files.into(),
    };
    let tracks = value.tracks.into_iter().map(TrackRowDto::from).collect();
    (album, tracks)
}

impl TryFrom<ArtistRowViewModel> for ArtistRowDto {
    type Error = crate::MobileBridgeError;

    fn try_from(value: ArtistRowViewModel) -> MobileBridgeResult<Self> {
        Ok(Self {
            artist_id: value.id.0,
            artist_name: value.name,
            album_count: 0,
            files: value.files.into(),
        })
    }
}

impl TryFrom<tape_app::ArtistsViewModel> for ArtistDataDto {
    type Error = crate::MobileBridgeError;

    fn try_from(value: tape_app::ArtistsViewModel) -> MobileBridgeResult<Self> {
        let (visible_start, visible_end) = range_bounds(value.window.metadata.visible_range)?;
        Ok(Self {
            total_count: u32::try_from(value.window.metadata.total_count)?,
            visible_start,
            visible_end,
            rows: value
                .window
                .rows
                .iter()
                .cloned()
                .map(ArtistRowDto::try_from)
                .collect::<Result<_, _>>()?,
        })
    }
}

impl TryFrom<ArtistViewModel> for ArtistDetailDto {
    type Error = crate::MobileBridgeError;

    fn try_from(value: ArtistViewModel) -> MobileBridgeResult<Self> {
        let artist = ArtistRowDto {
            artist_id: value.id.0.clone(),
            artist_name: value.name.clone(),
            album_count: u32::try_from(value.albums.len())?,
            files: value.files.into(),
        };
        let albums = (value.albums.into_iter())
            .map(|album| {
                let (album, tracks) = album_and_tracks(album);
                ArtistAlbumDto { album, tracks }
            })
            .collect();

        Ok(Self {
            artist_id: Some(value.id.0),
            artist: Some(artist),
            sections: ArtistSectionDto {
                albums,
                loose_tracks: Vec::new(),
            },
        })
    }
}

impl From<StatusViewModel> for StatusDto {
    fn from(value: StatusViewModel) -> Self {
        Self {
            last_error: value.last_error.map(|error| error.to_string()),
        }
    }
}

impl TryFrom<LibraryInfoViewModel> for LibraryInfoDto {
    type Error = crate::MobileBridgeError;

    fn try_from(value: LibraryInfoViewModel) -> MobileBridgeResult<Self> {
        Ok(Self {
            device_name: value.device_name,
            device_id: value.device_id,
            library_name: value.library_name,
            database_path: value.database_path.display().to_string(),
            files_path: value.files_path.display().to_string(),
            devices: value
                .devices
                .into_iter()
                .map(|device| DeviceDto {
                    id: device.id,
                    name: device.name,
                    this_device: device.this_device,
                    sync: device.sync.into(),
                })
                .collect(),
            invitation_code: value.invitation_code,
            devices_message: value.devices_message,
        })
    }
}

impl TryFrom<TracklistViewModel> for TracklistDto {
    type Error = crate::MobileBridgeError;

    fn try_from(value: TracklistViewModel) -> MobileBridgeResult<Self> {
        let (visible_start, visible_end) = range_bounds(value.visible_range)?;
        Ok(Self {
            replacement: value.replacement.map(|id| id.to_string()),
            total_count: u32::try_from(value.total_count)?,
            visible_start,
            visible_end,
            rows: value
                .rows
                .into_iter()
                .map(|track| TracklistEntryDto {
                    id: track.id.0,
                    title: track.title,
                    artist: track.artist,
                    kind: TracklistEntryKindDto::Manual,
                    position: None,
                })
                .collect(),
        })
    }
}

fn header_for(selected: LibraryGroupByDto) -> LibraryHeaderDto {
    LibraryHeaderDto {
        duration_seconds: 0,
        downloaded_bytes: 0,
        groups: [
            (LibraryGroupByDto::Track, "Titles"),
            (LibraryGroupByDto::Album, "Albums"),
            (LibraryGroupByDto::Artist, "Artists"),
        ]
        .into_iter()
        .map(|(kind, label)| LibraryGroupOptionDto {
            selected: kind == selected,
            kind,
            label: label.to_owned(),
        })
        .collect(),
    }
}

fn catalog_group(value: &CatalogViewModel) -> LibraryGroupByDto {
    match value {
        CatalogViewModel::Tracks(_) => LibraryGroupByDto::Track,
        CatalogViewModel::Albums(_) | CatalogViewModel::Album(_) => LibraryGroupByDto::Album,
        CatalogViewModel::Artists(_) | CatalogViewModel::Artist(_) => LibraryGroupByDto::Artist,
    }
}

fn duration_label(duration_ms: Option<u64>) -> String {
    let Some(duration_ms) = duration_ms else {
        return "--:--".to_owned();
    };
    let total_seconds = duration_ms / 1_000;
    let minutes = total_seconds / 60;
    let seconds = total_seconds % 60;
    format!("{minutes}:{seconds:02}")
}

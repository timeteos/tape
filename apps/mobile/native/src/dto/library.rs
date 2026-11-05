use serde::{Deserialize, Serialize};
use tape_app::{
    AlbumRowViewModel, AlbumSortAttribute, AlbumViewModel, ArtistRowViewModel, ArtistViewModel,
    CatalogGroupSort, CatalogViewModel, LibraryInfoViewModel, SearchBarViewModel, SortOrder,
    StatusViewModel, TrackAvailability, TrackRowViewModel, TrackSortAttribute, TracklistViewModel,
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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TrackAvailabilityDto {
    ReadyLocal,
    RemoteOnly,
    Missing,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TrackSortAttributeDto {
    Title,
    Album,
    Artist,
    Duration,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrackRowDto {
    pub id: String,
    pub title: String,
    pub album: String,
    pub artist: String,
    pub duration_label: String,
    pub disc_number: Option<u32>,
    pub track_number: Option<u32>,
    pub availability: TrackAvailabilityDto,
    pub tags: Vec<String>,
    pub is_selected: bool,
    pub is_current: bool,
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
    Name,
    Artist,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AlbumRowDto {
    pub album_id: Option<String>,
    pub album_title: String,
    pub artist_name: String,
    pub artwork_path: Option<String>,
    pub track_count: u32,
    pub track_ids: Vec<String>,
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
    pub track_count: u32,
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
pub struct SearchBarDto {
    pub query: String,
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
    pub downloads: DownloadsDto,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadsDto {
    pub waiting: usize,
    pub running: usize,
    pub done: usize,
    pub failed: usize,
    pub message: Option<String>,
    pub last_error: Option<String>,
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
        Ok(Self {
            header: header_for(group),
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
            duration_label: duration_label(value.duration_ms),
            disc_number: None,
            track_number: None,
            availability: value.availability.into(),
            tags: value.tag_ids.into_iter().map(|tag| tag.0).collect(),
            is_selected: false,
            is_current: false,
        }
    }
}

impl From<TrackAvailability> for TrackAvailabilityDto {
    fn from(value: TrackAvailability) -> Self {
        match value {
            TrackAvailability::Local(_) => Self::ReadyLocal,
            TrackAvailability::Remote => Self::RemoteOnly,
            TrackAvailability::Missing => Self::Missing,
        }
    }
}

impl TryFrom<tape_app::TracksViewModel> for TrackDataDto {
    type Error = crate::MobileBridgeError;

    fn try_from(value: tape_app::TracksViewModel) -> MobileBridgeResult<Self> {
        let (visible_start, visible_end) = range_bounds(value.visible_range)?;
        let first_sort = value.sort[0];
        Ok(Self {
            total_count: u32::try_from(value.total_count)?,
            visible_start,
            visible_end,
            rows: value.rows.into_iter().map(TrackRowDto::from).collect(),
            sort_attribute: first_sort.into(),
            sort_ascending: sort_is_up(first_sort),
        })
    }
}

impl From<TrackSortAttribute> for TrackSortAttributeDto {
    fn from(value: TrackSortAttribute) -> Self {
        match value {
            TrackSortAttribute::Title(_) => Self::Title,
            TrackSortAttribute::Artist(_) => Self::Artist,
            TrackSortAttribute::Duration(_) => Self::Duration,
            TrackSortAttribute::Album(_)
            | TrackSortAttribute::AlbumReleaseDate(_)
            | TrackSortAttribute::TrackNumber(_) => Self::Album,
        }
    }
}

impl TryFrom<AlbumRowViewModel> for AlbumRowDto {
    type Error = crate::MobileBridgeError;

    fn try_from(value: AlbumRowViewModel) -> MobileBridgeResult<Self> {
        Ok(Self {
            album_id: Some(value.id.0),
            album_title: value.title,
            artist_name: value.artist,
            artwork_path: value.artwork_path.map(|path| path.display().to_string()),
            track_count: 0,
            track_ids: Vec::new(),
        })
    }
}

impl TryFrom<tape_app::AlbumsViewModel> for AlbumDataDto {
    type Error = crate::MobileBridgeError;

    fn try_from(value: tape_app::AlbumsViewModel) -> MobileBridgeResult<Self> {
        let (visible_start, visible_end) = range_bounds(value.visible_range)?;
        let first_sort = value.sort[0];
        Ok(Self {
            total_count: u32::try_from(value.total_count)?,
            visible_start,
            visible_end,
            rows: value
                .rows
                .into_iter()
                .map(AlbumRowDto::try_from)
                .collect::<Result<_, _>>()?,
            sort_attribute: first_sort.into(),
            sort_ascending: album_sort_is_up(first_sort),
        })
    }
}

impl From<AlbumSortAttribute> for AlbumSortAttributeDto {
    fn from(value: AlbumSortAttribute) -> Self {
        match value {
            AlbumSortAttribute::Artist(_) => Self::Artist,
            AlbumSortAttribute::Title(_) | AlbumSortAttribute::Year(_) => Self::Name,
        }
    }
}

impl TryFrom<AlbumViewModel> for AlbumDetailDto {
    type Error = crate::MobileBridgeError;

    fn try_from(value: AlbumViewModel) -> MobileBridgeResult<Self> {
        let track_ids = value
            .tracks
            .iter()
            .map(|track| track.id.0.clone())
            .collect::<Vec<_>>();
        let track_count = u32::try_from(value.tracks.len())?;
        let album = AlbumRowDto {
            album_id: Some(value.id.0.clone()),
            album_title: value.name.clone(),
            artist_name: value.artist_name.clone(),
            artwork_path: value
                .artwork_path
                .clone()
                .map(|path| path.display().to_string()),
            track_count,
            track_ids,
        };

        Ok(Self {
            album_id: Some(value.id.0),
            album: Some(album),
            tracks: value.tracks.into_iter().map(TrackRowDto::from).collect(),
        })
    }
}

impl TryFrom<ArtistRowViewModel> for ArtistRowDto {
    type Error = crate::MobileBridgeError;

    fn try_from(value: ArtistRowViewModel) -> MobileBridgeResult<Self> {
        Ok(Self {
            artist_id: value.id.0,
            artist_name: value.name,
            album_count: 0,
            track_count: 0,
        })
    }
}

impl TryFrom<tape_app::ArtistsViewModel> for ArtistDataDto {
    type Error = crate::MobileBridgeError;

    fn try_from(value: tape_app::ArtistsViewModel) -> MobileBridgeResult<Self> {
        let (visible_start, visible_end) = range_bounds(value.visible_range)?;
        Ok(Self {
            total_count: u32::try_from(value.total_count)?,
            visible_start,
            visible_end,
            rows: value
                .rows
                .into_iter()
                .map(ArtistRowDto::try_from)
                .collect::<Result<_, _>>()?,
        })
    }
}

impl TryFrom<ArtistViewModel> for ArtistDetailDto {
    type Error = crate::MobileBridgeError;

    fn try_from(value: ArtistViewModel) -> MobileBridgeResult<Self> {
        let album_count = u32::try_from(value.albums.len())?;
        let track_count = u32::try_from(
            value
                .albums
                .iter()
                .map(|album| album.tracks.len())
                .sum::<usize>(),
        )?;
        let artist = ArtistRowDto {
            artist_id: value.id.0.clone(),
            artist_name: value.name.clone(),
            album_count,
            track_count,
        };
        let albums = value
            .albums
            .into_iter()
            .map(|album| {
                let tracks = album
                    .tracks
                    .into_iter()
                    .map(TrackRowDto::from)
                    .collect::<Vec<_>>();
                let track_ids = tracks
                    .iter()
                    .map(|track| track.id.clone())
                    .collect::<Vec<_>>();
                let album_row = AlbumRowDto {
                    album_id: Some(album.id.0),
                    album_title: album.name,
                    artist_name: album.artist_name,
                    artwork_path: album.artwork_path.map(|path| path.display().to_string()),
                    track_count: u32::try_from(tracks.len())?,
                    track_ids,
                };
                Ok(ArtistAlbumDto {
                    album: album_row,
                    tracks,
                })
            })
            .collect::<MobileBridgeResult<_>>()?;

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

impl From<SearchBarViewModel> for SearchBarDto {
    fn from(value: SearchBarViewModel) -> Self {
        Self { query: value.query }
    }
}

impl From<StatusViewModel> for StatusDto {
    fn from(value: StatusViewModel) -> Self {
        Self {
            last_error: value.last_error,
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
            downloads: DownloadsDto {
                waiting: value.downloads.waiting,
                running: value.downloads.running,
                done: value.downloads.done,
                failed: value.downloads.failed,
                message: value.downloads.message,
                last_error: value.downloads.failures.last().cloned(),
            },
        })
    }
}

impl TryFrom<TracklistViewModel> for TracklistDto {
    type Error = crate::MobileBridgeError;

    fn try_from(value: TracklistViewModel) -> MobileBridgeResult<Self> {
        let (visible_start, visible_end) = range_bounds(value.visible_range)?;
        Ok(Self {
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

fn sort_is_up(sort: TrackSortAttribute) -> bool {
    match sort {
        TrackSortAttribute::Title(order)
        | TrackSortAttribute::Artist(order)
        | TrackSortAttribute::Album(order)
        | TrackSortAttribute::AlbumReleaseDate(order)
        | TrackSortAttribute::TrackNumber(order)
        | TrackSortAttribute::Duration(order) => order == SortOrder::Up,
    }
}

fn album_sort_is_up(sort: AlbumSortAttribute) -> bool {
    match sort {
        AlbumSortAttribute::Title(order)
        | AlbumSortAttribute::Artist(order)
        | AlbumSortAttribute::Year(order) => order == SortOrder::Up,
    }
}

#[allow(dead_code)]
fn group_from_catalog_group(group: CatalogGroupSort) -> LibraryGroupByDto {
    match group {
        CatalogGroupSort::Track(_) => LibraryGroupByDto::Track,
        CatalogGroupSort::Album(_) => LibraryGroupByDto::Album,
        CatalogGroupSort::Artist => LibraryGroupByDto::Artist,
    }
}

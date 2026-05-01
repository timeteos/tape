use serde::{Deserialize, Serialize};
use tape_app::{
    AlbumData, AlbumDetailViewModel, AlbumDownloadStatus, AlbumSortAttribute, AlbumViewModel,
    ArtistAlbumViewModel, ArtistData, ArtistDetailViewModel, ArtistSectionViewModel,
    ArtistViewModel, EmptyLibraryViewModel, Group, LibraryData, LibraryErrorViewModel,
    LibraryHeaderViewModel, LibraryInfoViewModel, LibraryViewModel, SearchBarViewModel,
    StatusViewModel, TrackAvailability, TrackData, TrackRowViewModel, TrackSortAttribute,
    TracklistEntryKind, TracklistEntryViewModel, TracklistViewModel,
};
use tape_core::tracklist::{At, TrackListPosition};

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
    Empty(EmptyLibraryDto),
    Error(LibraryErrorDto),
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
pub struct EmptyLibraryDto;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryErrorDto {
    pub title: String,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TrackAvailabilityDto {
    ReadyLocal,
    Downloading,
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
pub enum AlbumDownloadStatusDto {
    Downloaded,
    Downloading,
    Partial,
    NotDownloaded,
    Empty,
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
    pub download_status: AlbumDownloadStatusDto,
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
    pub library_name: String,
    pub is_main_node: bool,
    pub local_storage_bytes: u64,
    pub database_path: String,
    pub files_path: String,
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

impl TryFrom<LibraryViewModel> for LibraryViewDto {
    type Error = crate::MobileBridgeError;

    fn try_from(value: LibraryViewModel) -> MobileBridgeResult<Self> {
        Ok(Self {
            header: value.header.into(),
            selected_track_id: value.selected_track_id.map(|id| id.0),
            data: value.data.try_into()?,
        })
    }
}

impl From<LibraryHeaderViewModel> for LibraryHeaderDto {
    fn from(value: LibraryHeaderViewModel) -> Self {
        Self {
            groups: value
                .groups
                .into_iter()
                .map(LibraryGroupOptionDto::from)
                .collect(),
        }
    }
}

impl From<Group> for LibraryGroupOptionDto {
    fn from(value: Group) -> Self {
        let kind = match value.kind() {
            tape_app::LibraryGroupBy::Track => LibraryGroupByDto::Track,
            tape_app::LibraryGroupBy::Album => LibraryGroupByDto::Album,
            tape_app::LibraryGroupBy::Artist => LibraryGroupByDto::Artist,
        };

        Self {
            label: value.kind().label().to_owned(),
            selected: value.selected(),
            kind,
        }
    }
}

impl TryFrom<LibraryData> for LibraryDataDto {
    type Error = crate::MobileBridgeError;

    fn try_from(value: LibraryData) -> MobileBridgeResult<Self> {
        Ok(match value {
            LibraryData::Empty(value) => Self::Empty(value.into()),
            LibraryData::Error(value) => Self::Error(value.into()),
            LibraryData::Track(value) => Self::Track(value.try_into()?),
            LibraryData::Album(value) => Self::Album(value.try_into()?),
            LibraryData::AlbumDetail(value) => Self::AlbumDetail(value.try_into()?),
            LibraryData::Artist(value) => Self::Artist(value.try_into()?),
            LibraryData::ArtistDetail(value) => Self::ArtistDetail(value.try_into()?),
        })
    }
}

impl From<EmptyLibraryViewModel> for EmptyLibraryDto {
    fn from(_: EmptyLibraryViewModel) -> Self {
        Self
    }
}

impl From<LibraryErrorViewModel> for LibraryErrorDto {
    fn from(value: LibraryErrorViewModel) -> Self {
        Self {
            title: value.title,
            message: value.message,
        }
    }
}

impl From<TrackRowViewModel> for TrackRowDto {
    fn from(value: TrackRowViewModel) -> Self {
        Self {
            id: value.id.0,
            title: value.title,
            album: value.album,
            artist: value.artist,
            duration_label: value.duration_label,
            disc_number: value.disc_number,
            track_number: value.track_number,
            availability: value.availability.into(),
            tags: value.tags.into_iter().map(|tag| tag.0).collect(),
            is_selected: value.is_selected,
            is_current: value.is_current,
        }
    }
}

impl From<TrackAvailability> for TrackAvailabilityDto {
    fn from(value: TrackAvailability) -> Self {
        match value {
            TrackAvailability::ReadyLocal => Self::ReadyLocal,
            TrackAvailability::Downloading => Self::Downloading,
            TrackAvailability::RemoteOnly => Self::RemoteOnly,
            TrackAvailability::Missing => Self::Missing,
        }
    }
}

impl TryFrom<TrackData> for TrackDataDto {
    type Error = crate::MobileBridgeError;

    fn try_from(value: TrackData) -> MobileBridgeResult<Self> {
        let (visible_start, visible_end) = range_bounds(value.visible_range)?;
        Ok(Self {
            total_count: u32::try_from(value.total_count)?,
            visible_start,
            visible_end,
            rows: value.rows.into_iter().map(TrackRowDto::from).collect(),
            sort_attribute: value.sort_attribute.into(),
            sort_ascending: value.sort_ascending,
        })
    }
}

impl From<TrackSortAttribute> for TrackSortAttributeDto {
    fn from(value: TrackSortAttribute) -> Self {
        match value {
            TrackSortAttribute::Title => Self::Title,
            TrackSortAttribute::Album => Self::Album,
            TrackSortAttribute::Artist => Self::Artist,
            TrackSortAttribute::Duration => Self::Duration,
        }
    }
}

impl TryFrom<AlbumViewModel> for AlbumRowDto {
    type Error = crate::MobileBridgeError;

    fn try_from(value: AlbumViewModel) -> MobileBridgeResult<Self> {
        Ok(Self {
            album_id: value.album_id.map(|id| id.0),
            album_title: value.album_title,
            artist_name: value.artist_name,
            artwork_path: value.artwork_path.map(|path| path.display().to_string()),
            track_count: u32::try_from(value.track_count)?,
            track_ids: value.track_ids.into_iter().map(|id| id.0).collect(),
            download_status: value.download_status.into(),
        })
    }
}

impl TryFrom<AlbumData> for AlbumDataDto {
    type Error = crate::MobileBridgeError;

    fn try_from(value: AlbumData) -> MobileBridgeResult<Self> {
        let (visible_start, visible_end) = range_bounds(value.visible_range)?;
        Ok(Self {
            total_count: u32::try_from(value.total_count)?,
            visible_start,
            visible_end,
            rows: value
                .rows
                .into_iter()
                .map(AlbumRowDto::try_from)
                .collect::<Result<_, _>>()?,
            sort_attribute: value.sort_attribute.into(),
            sort_ascending: value.sort_ascending,
        })
    }
}

impl From<AlbumSortAttribute> for AlbumSortAttributeDto {
    fn from(value: AlbumSortAttribute) -> Self {
        match value {
            AlbumSortAttribute::Name => Self::Name,
            AlbumSortAttribute::Artist => Self::Artist,
        }
    }
}

impl From<AlbumDownloadStatus> for AlbumDownloadStatusDto {
    fn from(value: AlbumDownloadStatus) -> Self {
        match value {
            AlbumDownloadStatus::Downloaded => Self::Downloaded,
            AlbumDownloadStatus::Downloading => Self::Downloading,
            AlbumDownloadStatus::Partial => Self::Partial,
            AlbumDownloadStatus::NotDownloaded => Self::NotDownloaded,
            AlbumDownloadStatus::Empty => Self::Empty,
        }
    }
}

impl TryFrom<AlbumDetailViewModel> for AlbumDetailDto {
    type Error = crate::MobileBridgeError;

    fn try_from(value: AlbumDetailViewModel) -> MobileBridgeResult<Self> {
        Ok(Self {
            album_id: value.album_id.map(|id| id.0),
            album: value.album.map(AlbumRowDto::try_from).transpose()?,
            tracks: value.tracks.into_iter().map(TrackRowDto::from).collect(),
        })
    }
}

impl TryFrom<ArtistViewModel> for ArtistRowDto {
    type Error = crate::MobileBridgeError;

    fn try_from(value: ArtistViewModel) -> MobileBridgeResult<Self> {
        Ok(Self {
            artist_id: value.artist_id.0,
            artist_name: value.artist_name,
            album_count: u32::try_from(value.album_count)?,
            track_count: u32::try_from(value.track_count)?,
        })
    }
}

impl TryFrom<ArtistData> for ArtistDataDto {
    type Error = crate::MobileBridgeError;

    fn try_from(value: ArtistData) -> MobileBridgeResult<Self> {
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

impl TryFrom<ArtistAlbumViewModel> for ArtistAlbumDto {
    type Error = crate::MobileBridgeError;

    fn try_from(value: ArtistAlbumViewModel) -> MobileBridgeResult<Self> {
        Ok(Self {
            album: value.album.try_into()?,
            tracks: value.tracks.into_iter().map(TrackRowDto::from).collect(),
        })
    }
}

impl TryFrom<ArtistSectionViewModel> for ArtistSectionDto {
    type Error = crate::MobileBridgeError;

    fn try_from(value: ArtistSectionViewModel) -> MobileBridgeResult<Self> {
        Ok(Self {
            albums: value
                .albums
                .into_iter()
                .map(ArtistAlbumDto::try_from)
                .collect::<Result<_, _>>()?,
            loose_tracks: value
                .loose_tracks
                .into_iter()
                .map(TrackRowDto::from)
                .collect(),
        })
    }
}

impl TryFrom<ArtistDetailViewModel> for ArtistDetailDto {
    type Error = crate::MobileBridgeError;

    fn try_from(value: ArtistDetailViewModel) -> MobileBridgeResult<Self> {
        Ok(Self {
            artist_id: value.artist_id.map(|id| id.0),
            artist: value.artist.map(ArtistRowDto::try_from).transpose()?,
            sections: value.sections.try_into()?,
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

impl From<LibraryInfoViewModel> for LibraryInfoDto {
    fn from(value: LibraryInfoViewModel) -> Self {
        Self {
            library_name: value.library_name,
            is_main_node: value.is_main_node,
            local_storage_bytes: value.local_storage_bytes,
            database_path: value.database_path.display().to_string(),
            files_path: value.files_path.display().to_string(),
        }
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
                .map(TracklistEntryDto::try_from)
                .collect::<Result<_, _>>()?,
        })
    }
}

impl TryFrom<TracklistEntryViewModel> for TracklistEntryDto {
    type Error = crate::MobileBridgeError;

    fn try_from(value: TracklistEntryViewModel) -> MobileBridgeResult<Self> {
        Ok(Self {
            id: value.id.0,
            title: value.title,
            artist: value.artist,
            kind: value.kind.into(),
            position: value
                .position
                .map(TracklistPositionDto::try_from)
                .transpose()?,
        })
    }
}

impl From<TracklistEntryKind> for TracklistEntryKindDto {
    fn from(value: TracklistEntryKind) -> Self {
        match value {
            TracklistEntryKind::Current => Self::Current,
            TracklistEntryKind::History => Self::History,
            TracklistEntryKind::Manual => Self::Manual,
            TracklistEntryKind::Generated => Self::Generated,
        }
    }
}

impl TryFrom<TrackListPosition> for TracklistPositionDto {
    type Error = crate::MobileBridgeError;

    fn try_from(value: TrackListPosition) -> MobileBridgeResult<Self> {
        Ok(Self {
            at: value.at.into(),
            index: u32::try_from(value.index)?,
        })
    }
}

impl From<At> for TracklistPositionAtDto {
    fn from(value: At) -> Self {
        match value {
            At::History => Self::History,
            At::Added => Self::Added,
            At::Generated => Self::Generated,
        }
    }
}

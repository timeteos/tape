use crate::dto::ShareDto;
use serde::{Deserialize, Serialize};
use tape_app::{
    AlbumRowViewModel, AlbumViewModel, ArtistRowViewModel, ArtistViewModel, CatalogVersion,
    CatalogViewModel, CollectionAvailability, CollectionState, DevicePlatform, FileStatus, GroupBy,
    LibraryInfoViewModel, ListingRail, Repeat, RequestType, SortValue, StatusViewModel,
    TrackRowViewModel, TracklistVersion, TracklistViewModel,
};
use tape_core::{AlbumSort, ArtistLink, TrackSort};

use crate::MobileBridgeResult;
use crate::dto::{ArtworkDto, HomeDto};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub enum LibraryGroupByDto {
    Track,
    Album,
    Artist,
}

impl From<LibraryGroupByDto> for GroupBy {
    fn from(value: LibraryGroupByDto) -> Self {
        match value {
            LibraryGroupByDto::Track => Self::Track,
            LibraryGroupByDto::Album => Self::Album,
            LibraryGroupByDto::Artist => Self::Artist,
        }
    }
}

impl From<GroupBy> for LibraryGroupByDto {
    fn from(value: GroupBy) -> Self {
        match value {
            GroupBy::Track => Self::Track,
            GroupBy::Album => Self::Album,
            GroupBy::Artist => Self::Artist,
        }
    }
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
    Home(HomeDto),
    Track(TrackDataDto),
    Album(AlbumDataDto),
    Artist(ArtistDataDto),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryViewDto {
    pub version: CatalogVersion,
    /// Canonical scroll-restoration key for listings (view, full sort spec,
    /// and `local_only`), absent on Home.
    pub scroll_key: Option<String>,
    pub header: LibraryHeaderDto,
    /// The tag selection the listing was read under. It can differ for a
    /// moment from `TagsDto`'s, which is patched separately.
    pub listing_tags: Option<Vec<String>>,
    pub local_only: bool,
    pub data: LibraryDataDto,
}

/// A track's audio file on this device: `tape_app::FileStatus`, the same
/// vocabulary as the desktop's.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FileStatusDto {
    Local,
    /// Requested and queued: waiting for the transfer to start.
    Pending,
    /// Being downloaded: the downloads' `running` has its bytes once they arrive.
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
    pub pending: u32,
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
    Pending,
    Downloading,
    AllHere,
}

impl From<tape_app::CollectionFiles> for CollectionFilesDto {
    fn from(value: tape_app::CollectionFiles) -> Self {
        Self {
            tracks: value.tracks,
            local: value.local,
            downloading: value.downloading,
            pending: value.pending,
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
                CollectionState::Pending => CollectionStateDto::Pending,
                CollectionState::Downloading => CollectionStateDto::Downloading,
                CollectionState::AllHere => CollectionStateDto::AllHere,
            },
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub enum TrackSortAttributeDto {
    TagOrder,
    Title,
    Album,
    Artist,
    Year,
    AlbumYear,
    TrackNumber,
    Duration,
    Listens,
    Elo,
    Size,
}

/// An artist's page: where a track's artist leads.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArtistLinkDto {
    pub id: String,
    pub name: String,
}

impl From<ArtistLink> for ArtistLinkDto {
    fn from(value: ArtistLink) -> Self {
        Self {
            id: value.id.0,
            name: value.name,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrackRowDto {
    pub id: String,
    /// Its number on its album (on its disc), when tagged.
    pub track_number: Option<u32>,
    pub title: String,
    pub album: String,
    /// In a list, the album credit and the track's other artists; in the
    /// queue, all the artists.
    pub artist: String,
    /// On album and artist pages, the track's artists ("B, A & C"), or ""
    /// when the album credit is the only one.
    pub artist_line: String,
    /// The pages "Go to album" and "Go to <artist>" open; `None` for the album
    /// when it has none.
    pub album_id: Option<String>,
    pub artists: Vec<ArtistLinkDto>,
    pub artwork: Option<ArtworkDto>,
    pub duration_label: String,
    /// The audio file: the downloads' `running` is keyed by it.
    pub blob: Option<String>,
    pub file: FileStatusDto,
    /// Why its download failed, when `file` is `failed`.
    pub failure: Option<String>,
    /// The other members that reported having the file (`DeviceDto::id`).
    pub reported_on: Vec<String>,
}

/// A row of the listing shown as a rail drag shows it (ADR 0012): what it
/// reads, nothing to act on. A listing's first publication has none: they
/// follow with its rail.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RailRowDto {
    pub blob: Option<String>,
    /// Its index in the listing.
    pub index: u32,
    pub title: String,
    pub subtitle: String,
    /// A track's duration.
    pub detail: Option<String>,
    pub artwork: Option<ArtworkDto>,
    /// Last known file status for a track; collections have none.
    pub file: Option<FileStatusDto>,
}

impl RailRowDto {
    /// The rail rows of `view`: none outside a listing.
    pub fn of(view: &CatalogViewModel) -> MobileBridgeResult<Vec<Self>> {
        fn rows<Row>(
            rows: &[tape_app::RailRow<Row>],
            to_dto: impl Fn(u32, &Row) -> RailRowDto,
        ) -> MobileBridgeResult<Vec<RailRowDto>> {
            rows.iter()
                .map(|entry| Ok(to_dto(u32::try_from(entry.index)?, &entry.row)))
                .collect()
        }
        let artwork = |artwork: &Option<tape_app::Artwork>| artwork.as_ref().map(ArtworkDto::from);
        match view {
            CatalogViewModel::Tracks(view) => rows(&view.window.rail_rows, |index, track| Self {
                blob: track.blob.map(|b| b.to_text()),
                index,
                title: track.title.clone(),
                subtitle: [Some(track.artist.as_str()), track.album.as_deref()]
                    .into_iter()
                    .flatten()
                    .filter(|part| !part.is_empty())
                    .collect::<Vec<_>>()
                    .join(" · "),
                detail: Some(duration_label(track.duration_ms)),
                artwork: artwork(&track.artwork),
                file: Some((&track.file).into()),
            }),
            CatalogViewModel::Albums(view) => rows(&view.window.rail_rows, |index, album| Self {
                blob: None,
                index,
                title: album.title.clone(),
                subtitle: album.artist.clone(),
                detail: album.year.map(|year| year.to_string()),
                artwork: artwork(&album.artwork),
                file: None,
            }),
            CatalogViewModel::Artists(view) => rows(&view.window.rail_rows, |index, artist| Self {
                blob: None,
                index,
                title: artist.name.clone(),
                subtitle: match artist.files.tracks {
                    1 => "1 song".to_owned(),
                    count => format!("{count} songs"),
                },
                detail: None,
                artwork: artwork(&artist.artwork),
                file: None,
            }),
            _ => Ok(Vec::new()),
        }
    }
}

/// `tape_app::ListingRail` (ADR 0012): tick `i` stands for row `i * step`
/// of the listing, whose first sort key it reads.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RailDto {
    pub step: u32,
    /// What the card shows for each tick, formatted as the desktop's:
    /// `null` for a tick without a value.
    pub ticks: Vec<Option<String>>,
}

impl TryFrom<&ListingRail> for RailDto {
    type Error = crate::MobileBridgeError;

    fn try_from(value: &ListingRail) -> MobileBridgeResult<Self> {
        Ok(Self {
            step: u32::try_from(value.step)?,
            ticks: (value.ticks.iter())
                .map(|tick| tick.as_ref().map(tick_label))
                .collect(),
        })
    }
}

/// A tick's value as text, as the desktop's card shows it: durations read
/// `mm:ss` (`h:mm:ss` from an hour), years and names as they are.
fn tick_label(value: &SortValue) -> String {
    match value {
        SortValue::Text(text) => text.clone(),
        SortValue::Year(year) => year.to_string(),
        SortValue::Seconds(seconds) => {
            let (hours, minutes, seconds) = (seconds / 3_600, seconds / 60 % 60, seconds % 60);
            if hours > 0 {
                format!("{hours}:{minutes:02}:{seconds:02}")
            } else {
                format!("{minutes:02}:{seconds:02}")
            }
        }
        SortValue::Count(count) => count.to_string(),
        SortValue::Bytes(bytes) => format!("{:.1} MB", *bytes as f64 / 1e6),
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SortKeyDto<T> {
    pub attribute: T,
    pub ascending: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrackDataDto {
    pub total_count: u32,
    pub visible_start: u32,
    pub visible_end: u32,
    pub rows: Vec<TrackRowDto>,
    pub rail: RailDto,
    pub sort: Vec<SortKeyDto<TrackSortAttributeDto>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub enum AlbumSortAttributeDto {
    Title,
    Artist,
    ArtistName,
    Year,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AlbumRowDto {
    pub album_id: String,
    pub album_title: String,
    pub artist_name: String,
    pub year: Option<u32>,
    pub artwork: Option<ArtworkDto>,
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
    pub rail: RailDto,
    pub sort: Vec<SortKeyDto<AlbumSortAttributeDto>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AlbumDetailDto {
    pub album_id: String,
    pub album: AlbumRowDto,
    /// The album's artist, where it has one: its credit opens their page.
    pub artist_id: Option<String>,
    pub year: Option<u32>,
    /// The tracks' length together, as "1 h 13 min" or "42 min".
    pub length_label: String,
    pub tracks: Vec<TrackRowDto>,
    /// Its discs when it has several, in order; none for one disc.
    pub discs: Vec<AlbumDiscDto>,
}

/// One disc of an album of several.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AlbumDiscDto {
    /// `None`: its tracks have no disc number.
    pub number: Option<u32>,
    /// Its first track, in `AlbumDetailDto::tracks`.
    pub start: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArtistRowDto {
    pub artist_id: String,
    pub artist_name: String,
    pub artwork: Option<ArtworkDto>,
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
    pub rail: RailDto,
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
    pub featured_albums: Vec<ArtistAlbumDto>,
    pub loose_tracks: Vec<TrackRowDto>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArtistDetailDto {
    pub artist_id: String,
    pub artwork: Option<ArtworkDto>,
    pub artist: ArtistRowDto,
    pub sections: ArtistSectionDto,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ErrorNoticeDto {
    pub id: u64,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StatusDto {
    pub last_error: Option<String>,
    /// The latest error, to show once: each has a new id, even with the same text.
    pub error_notice: Option<ErrorNoticeDto>,
    /// The music being shared with another device, sent or received.
    pub share: Option<ShareDto>,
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
    pub invitation_code: Option<String>,
    pub devices_message: Option<String>,
    pub syncing: bool,
}

/// `tape_app::DownloadsViewModel`: published a few times a second at most,
/// on its own so that progress does not send anything else again.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadsDto {
    /// Files remain (audio or covers), or failures not dismissed: the top
    /// bars show the button.
    pub active: bool,
    pub remaining: usize,
    pub remaining_bytes: u64,
    pub done: usize,
    pub done_bytes: u64,
    /// Covers queued or running, and done since none remained.
    pub covers_remaining: usize,
    pub covers_done: usize,
    /// Rolling transfer rate across active audio downloads, in bytes per second.
    pub bytes_per_second: Option<u64>,
    pub running: Vec<RunningFileDto>,
    /// The audio files downloaded last: their rows may still say
    /// `downloading`.
    pub finished: Vec<String>,
    pub failures: Vec<FailedFileDto>,
    /// Why nothing downloads any more (a full disk).
    pub paused: Option<String>,
    /// About the last request or removal.
    pub message: Option<String>,
    /// The scope whose files are being deleted, as the UI names scopes.
    pub removing: Option<ScopeDto>,
    /// "Cancel all" left automatic downloads on.
    pub warning: Option<String>,
    /// Bytes still wanted after automatic downloads reached the free-space margin.
    pub auto_download_stopped: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunningFileDto {
    pub blob: String,
    pub received: u64,
    pub size: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FailedFileDto {
    pub blob: String,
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
            covers_remaining: value.covers_remaining,
            covers_done: value.covers_done,
            bytes_per_second: value.bytes_per_second,
            running: (value.running.into_iter())
                .map(|file| RunningFileDto {
                    blob: file.blob.to_text(),
                    received: file.received,
                    size: file.size,
                })
                .collect(),
            finished: (value.finished.into_iter())
                .map(|blob| blob.to_text())
                .collect(),
            failures: (value.failures.into_iter())
                .map(|file| FailedFileDto {
                    blob: file.blob.to_text(),
                    reason: file.reason,
                })
                .collect(),
            paused: value.paused,
            message: value.message,
            removing: value.removing.as_ref().and_then(ScopeDto::of),
            warning: value.warning,
            auto_download_stopped: value.auto_download_stopped,
        }
    }
}

/// A scope as the UI names it, the other way from `parse_scope`: its kind
/// (`track`, `files`, `album`, `artist`, `tags`, `library`) and its id, a
/// JSON list for `files` and `tags`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScopeDto {
    pub kind: String,
    pub id: String,
}

impl ScopeDto {
    /// `None` for a scope the UI has no name for (a selection of tracks,
    /// several albums or artists).
    fn of(scope: &tape_app::DownloadScope) -> Option<Self> {
        use tape_app::DownloadScope;
        let list = |ids: Vec<String>| serde_json::to_string(&ids).expect("strings serialize");
        let (kind, id) = match scope {
            DownloadScope::Track(track) => ("track", track.0.clone()),
            DownloadScope::Files(blobs) => {
                ("files", list(blobs.iter().map(|b| b.to_text()).collect()))
            }
            DownloadScope::Albums(albums) if albums.len() == 1 => ("album", albums[0].0.clone()),
            DownloadScope::Artists(artists) if artists.len() == 1 => {
                ("artist", artists[0].0.clone())
            }
            DownloadScope::Tags(tags) => ("tags", list(tags.iter().map(|t| t.0.clone()).collect())),
            DownloadScope::Library => ("library", String::new()),
            DownloadScope::Tracks(_) | DownloadScope::Albums(_) | DownloadScope::Artists(_) => {
                return None;
            }
        };
        Some(Self {
            kind: kind.to_owned(),
            id,
        })
    }
}

/// `TapeApp::plan_download`: what downloading a scope would fetch.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadPlanDto {
    pub tracks: u32,
    pub bytes: u64,
    /// The other devices that reported having some of those files, by name.
    pub sources: Vec<String>,
    pub free_bytes: Option<u64>,
}

impl From<tape_app::DownloadPlan> for DownloadPlanDto {
    fn from(value: tape_app::DownloadPlan) -> Self {
        Self {
            tracks: value.tracks,
            bytes: value.bytes,
            sources: value.sources,
            free_bytes: value.free_bytes,
        }
    }
}

/// `TapeApp::plan_removal`: counts for library deletion and local file removal.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemovalPlanDto {
    pub scope_tracks: u32,
    pub tracks: u32,
    pub bytes: u64,
    /// Files no other member reported having: deleted all the same.
    pub last_copies: u32,
    /// Local tracks in scope that automatic downloads keep.
    pub auto_kept: u32,
    /// The track playing, kept, if it is in the scope.
    pub playing: Option<String>,
}

impl From<tape_app::RemovalPlan> for RemovalPlanDto {
    fn from(value: tape_app::RemovalPlan) -> Self {
        Self {
            scope_tracks: value.scope_tracks,
            tracks: value.tracks,
            bytes: value.bytes,
            last_copies: value.last_copies,
            auto_kept: value.auto_kept,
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
    pub platform: Option<DevicePlatformDto>,
    pub sync: DeviceSyncDto,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DevicePlatformDto {
    Linux,
    MacOs,
    Windows,
    Android,
    Ios,
}

impl From<DevicePlatform> for DevicePlatformDto {
    fn from(value: DevicePlatform) -> Self {
        match value {
            DevicePlatform::Linux => Self::Linux,
            DevicePlatform::MacOs => Self::MacOs,
            DevicePlatform::Windows => Self::Windows,
            DevicePlatform::Android => Self::Android,
            DevicePlatform::Ios => Self::Ios,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceSyncDto {
    pub state: SyncStateDto,
    pub reachability: ReachabilityDto,
    pub can_provide_files: bool,
}

/// `tape_app::SyncState`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    tag = "kind"
)]
pub enum SyncStateDto {
    Syncing,
    Pairing { percent: u8 },
    LastSynced { at_ms: Option<u64> },
    Error { message: String },
}

/// `tape_app::Reachability`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ReachabilityDto {
    Reachable,
    Unreachable,
    Failing,
}

impl From<tape_app::DeviceSyncViewModel> for DeviceSyncDto {
    fn from(sync: tape_app::DeviceSyncViewModel) -> Self {
        use tape_app::{Reachability, SyncState};
        let can_provide_files = sync.can_provide_files();
        Self {
            state: match sync.state {
                SyncState::Syncing => SyncStateDto::Syncing,
                SyncState::Pairing { percent } => SyncStateDto::Pairing { percent },
                SyncState::LastSynced(at_ms) => SyncStateDto::LastSynced { at_ms },
                SyncState::Error(message) => SyncStateDto::Error { message },
            },
            reachability: match sync.reachability {
                Reachability::Reachable => ReachabilityDto::Reachable,
                Reachability::Unreachable => ReachabilityDto::Unreachable,
                Reachability::Failing => ReachabilityDto::Failing,
            },
            can_provide_files,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub enum RepeatDto {
    Off,
    All,
    One,
}

impl From<Repeat> for RepeatDto {
    fn from(value: Repeat) -> Self {
        match value {
            Repeat::Off => Self::Off,
            Repeat::All => Self::All,
            Repeat::One => Self::One,
        }
    }
}

impl From<RepeatDto> for Repeat {
    fn from(value: RepeatDto) -> Self {
        match value {
            RepeatDto::Off => Self::Off,
            RepeatDto::All => Self::All,
            RepeatDto::One => Self::One,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TracklistEntryDto {
    pub id: String,
    /// The entry's own id, kept as it moves; a string, as JavaScript reads it.
    pub entry: String,
    pub title: String,
    pub artist: String,
    /// For the menu's "Go to album": empty for a track the catalog no longer has.
    pub album: String,
    pub album_id: Option<String>,
    /// The menu's "Go to" pages.
    pub artists: Vec<ArtistLinkDto>,
    pub artwork: Option<ArtworkDto>,
    pub duration_ms: Option<u64>,
    pub file: FileStatusDto,
    pub position: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TracklistDto {
    pub version: TracklistVersion,
    pub replacement: Option<String>,
    pub total_count: u32,
    pub visible_start: u32,
    pub visible_end: u32,
    pub rows: Vec<TracklistEntryDto>,
    pub head: Option<u32>,
    pub queue_len: u32,
    pub repeat: RepeatDto,
}

fn range_bounds(range: std::ops::Range<usize>) -> MobileBridgeResult<(u32, u32)> {
    Ok((u32::try_from(range.start)?, u32::try_from(range.end)?))
}

fn listing_scroll_key(value: &CatalogViewModel) -> Option<String> {
    let listing = value.listing()?;
    let local = if listing.local_only { "local" } else { "all" };
    Some(match value {
        CatalogViewModel::Tracks(v) => {
            let scope = match &listing.request {
                RequestType::Home => return None,
                RequestType::FullLibrary(_) => "all".to_owned(),
                RequestType::TagView(selection) => format!(
                    "tags:{}",
                    selection
                        .ids()
                        .iter()
                        .map(|id| id.0.as_str())
                        .collect::<Vec<_>>()
                        .join(",")
                ),
            };
            let sort = v
                .sort
                .iter()
                .map(|o| format!("{:?}:{}", o.sort, if o.ascending { "a" } else { "d" }))
                .collect::<Vec<_>>()
                .join(",");
            format!("tracks|{scope}|{local}|{sort}")
        }
        CatalogViewModel::Albums(v) => {
            let sort = v
                .sort
                .iter()
                .map(|o| format!("{:?}:{}", o.sort, if o.ascending { "a" } else { "d" }))
                .collect::<Vec<_>>()
                .join(",");
            format!("albums|{local}|{sort}")
        }
        CatalogViewModel::Artists(_) => format!("artists|{local}"),
        CatalogViewModel::Home(_) => return None,
    })
}

impl LibraryViewDto {
    pub(crate) fn new(value: CatalogViewModel, local_only: bool) -> MobileBridgeResult<Self> {
        let version = value.version();
        let scroll_key = listing_scroll_key(&value);
        let group = catalog_group(&value);
        let listing = value.listing();
        let totals = listing.map(|listing| listing.totals).unwrap_or_default();
        let local_only = listing.map_or(local_only, |listing| listing.local_only);
        let listing_tags = listing
            .and_then(|listing| listing.request.selected_tags())
            .map(|tags| tags.iter().map(|tag| tag.0.clone()).collect());
        let mut header = header_for(group);
        header.duration_seconds = totals.duration_seconds;
        header.downloaded_bytes = totals.downloaded_bytes;
        Ok(Self {
            version,
            scroll_key,
            header,
            listing_tags,
            local_only,
            data: value.try_into()?,
        })
    }
}

impl TryFrom<CatalogViewModel> for LibraryDataDto {
    type Error = crate::MobileBridgeError;

    fn try_from(value: CatalogViewModel) -> MobileBridgeResult<Self> {
        Ok(match value {
            CatalogViewModel::Home(value) => Self::Home(value.into()),
            CatalogViewModel::Tracks(value) => Self::Track(value.try_into()?),
            CatalogViewModel::Albums(value) => Self::Album(value.try_into()?),
            CatalogViewModel::Artists(value) => Self::Artist(value.try_into()?),
        })
    }
}

impl From<TrackRowViewModel> for TrackRowDto {
    fn from(value: TrackRowViewModel) -> Self {
        Self {
            id: value.id.0,
            track_number: value.track_number,
            title: value.title,
            album: value.album.unwrap_or_default(),
            artist: value.artist,
            artist_line: value.artist_line,
            album_id: value.album_id.map(|id| id.0),
            artists: value.artists.into_iter().map(Into::into).collect(),
            artwork: value.artwork.as_ref().map(ArtworkDto::from),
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
            FileStatus::Pending => Self::Pending,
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
            rail: (&value.window.metadata.rail).try_into()?,
            sort: value
                .sort
                .iter()
                .map(|key| SortKeyDto {
                    attribute: key.sort.into(),
                    ascending: key.ascending,
                })
                .collect(),
        })
    }
}

impl From<TrackSort> for TrackSortAttributeDto {
    fn from(value: TrackSort) -> Self {
        match value {
            TrackSort::TagOrder => Self::TagOrder,
            TrackSort::Title => Self::Title,
            TrackSort::Artist => Self::Artist,
            TrackSort::Duration => Self::Duration,
            TrackSort::Year => Self::Year,
            TrackSort::AlbumYear => Self::AlbumYear,
            TrackSort::Album => Self::Album,
            TrackSort::TrackNumber => Self::TrackNumber,
            TrackSort::Listens => Self::Listens,
            TrackSort::Elo => Self::Elo,
            TrackSort::Size => Self::Size,
        }
    }
}

impl From<AlbumRowViewModel> for AlbumRowDto {
    fn from(value: AlbumRowViewModel) -> Self {
        Self {
            album_id: value.id.0,
            album_title: value.title,
            artist_name: value.artist,
            year: value.year,
            artwork: value.artwork.as_ref().map(ArtworkDto::from),
            files: value.files.into(),
        }
    }
}

impl TryFrom<tape_app::AlbumsViewModel> for AlbumDataDto {
    type Error = crate::MobileBridgeError;

    fn try_from(value: tape_app::AlbumsViewModel) -> MobileBridgeResult<Self> {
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
                .map(AlbumRowDto::from)
                .collect(),
            rail: (&value.window.metadata.rail).try_into()?,
            sort: value
                .sort
                .iter()
                .map(|key| SortKeyDto {
                    attribute: key.sort.into(),
                    ascending: key.ascending,
                })
                .collect(),
        })
    }
}

impl From<AlbumSort> for AlbumSortAttributeDto {
    fn from(value: AlbumSort) -> Self {
        match value {
            AlbumSort::Artist => Self::Artist,
            AlbumSort::ArtistName => Self::ArtistName,
            AlbumSort::Title => Self::Title,
            AlbumSort::Year => Self::Year,
        }
    }
}

impl TryFrom<AlbumViewModel> for AlbumDetailDto {
    type Error = crate::MobileBridgeError;

    fn try_from(value: AlbumViewModel) -> MobileBridgeResult<Self> {
        let year = value.year;
        let artist_id = value.artist_id.clone().map(|id| id.0);
        let length_ms = (value.tracks.iter())
            .filter_map(|track| track.duration_ms)
            .sum();
        let discs = (value.discs.iter())
            .map(|disc| {
                Ok(AlbumDiscDto {
                    number: disc.number,
                    start: u32::try_from(disc.tracks.start)?,
                })
            })
            .collect::<MobileBridgeResult<_>>()?;
        let (album, tracks) = album_and_tracks(value);
        Ok(Self {
            album_id: album.album_id.clone(),
            album,
            artist_id,
            year,
            length_label: length_label(length_ms),
            tracks,
            discs,
        })
    }
}

/// A length of minutes: "1 h 13 min", "42 min".
fn length_label(ms: u64) -> String {
    let minutes = (ms + 30_000) / 60_000;
    match (minutes / 60, minutes % 60) {
        (0, minutes) => format!("{minutes} min"),
        (hours, 0) => format!("{hours} h"),
        (hours, minutes) => format!("{hours} h {minutes} min"),
    }
}

fn album_and_tracks(value: AlbumViewModel) -> (AlbumRowDto, Vec<TrackRowDto>) {
    let album = AlbumRowDto {
        album_id: value.id.0,
        album_title: value.name,
        artist_name: value.artist_name,
        year: value.year,
        artwork: value.artwork.as_ref().map(ArtworkDto::from),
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
            artwork: value.artwork.as_ref().map(ArtworkDto::from),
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
            rail: (&value.window.metadata.rail).try_into()?,
        })
    }
}

impl TryFrom<ArtistViewModel> for ArtistDetailDto {
    type Error = crate::MobileBridgeError;

    fn try_from(value: ArtistViewModel) -> MobileBridgeResult<Self> {
        let detail_artwork = value.artwork().map(ArtworkDto::from);
        let artist = ArtistRowDto {
            artist_id: value.id.0.clone(),
            artist_name: value.name.clone(),
            artwork: value.avatar_artwork.as_ref().map(ArtworkDto::from),
            album_count: u32::try_from(value.albums.len())?,
            files: value.files.into(),
        };
        let mut albums = Vec::new();
        let mut featured_albums = Vec::new();
        for album in value.albums {
            let is_own = album.artist_id.as_ref() == Some(&value.id);
            let (album, tracks) = album_and_tracks(album);
            let item = ArtistAlbumDto { album, tracks };
            if is_own {
                albums.push(item);
            } else {
                featured_albums.push(item);
            }
        }

        Ok(Self {
            artist_id: artist.artist_id.clone(),
            artwork: detail_artwork,
            artist,
            sections: ArtistSectionDto {
                albums,
                featured_albums,
                loose_tracks: Vec::new(),
            },
        })
    }
}

impl From<StatusViewModel> for StatusDto {
    fn from(value: StatusViewModel) -> Self {
        Self {
            error_notice: value.notice.filter(|notice| !notice.warning).map(|notice| {
                ErrorNoticeDto {
                    id: notice.id,
                    text: notice.text,
                }
            }),
            last_error: value.last_error.map(|error| error.to_string()),
            share: value.share.map(ShareDto::from),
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
                    platform: device.platform.map(DevicePlatformDto::from),
                    sync: device.sync.into(),
                })
                .collect(),
            invitation_code: value.invitation_code,
            devices_message: value.devices_message,
            syncing: value.syncing,
        })
    }
}

impl TryFrom<TracklistViewModel> for TracklistDto {
    type Error = crate::MobileBridgeError;

    fn try_from(value: TracklistViewModel) -> MobileBridgeResult<Self> {
        let (visible_start, visible_end) = range_bounds(value.visible_range)?;
        Ok(Self {
            version: value.version,
            replacement: value.replacement.map(|id| id.to_string()),
            total_count: u32::try_from(value.total_count)?,
            visible_start,
            visible_end,
            rows: tracklist_entries(value.rows, value.entries, visible_start..visible_end),
            head: value.head.map(u32::try_from).transpose()?,
            queue_len: u32::try_from(value.queue_len)?,
            repeat: value.repeat.into(),
        })
    }
}

fn tracklist_entries(
    rows: Vec<TrackRowViewModel>,
    entries: Vec<u64>,
    positions: std::ops::Range<u32>,
) -> Vec<TracklistEntryDto> {
    rows.into_iter()
        .zip(entries)
        .zip(positions)
        .map(|((track, entry), position)| TracklistEntryDto {
            id: track.id.0,
            entry: entry.to_string(),
            title: track.title,
            artist: track.artist,
            album: track.album.unwrap_or_default(),
            album_id: track.album_id.map(|id| id.0),
            artists: track.artists.into_iter().map(Into::into).collect(),
            artwork: track.artwork.as_ref().map(ArtworkDto::from),
            duration_ms: track.duration_ms,
            file: (&track.file).into(),
            position,
        })
        .collect()
}

fn header_for(selected: Option<LibraryGroupByDto>) -> LibraryHeaderDto {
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
            selected: selected.as_ref() == Some(&kind),
            kind,
            label: label.to_owned(),
        })
        .collect(),
    }
}

fn catalog_group(value: &CatalogViewModel) -> Option<LibraryGroupByDto> {
    Some(match value {
        CatalogViewModel::Home(_) => return None,
        CatalogViewModel::Tracks(_) => LibraryGroupByDto::Track,
        CatalogViewModel::Albums(_) => LibraryGroupByDto::Album,
        CatalogViewModel::Artists(_) => LibraryGroupByDto::Artist,
    })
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

#[cfg(test)]
mod tests;

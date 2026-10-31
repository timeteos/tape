use std::ops::Range;
use std::path::PathBuf;

use tape_core::{AlbumId, ArtistId, TagId, TrackId};

pub type TrackSortSpec = [TrackSortAttribute; 4];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SortOrder {
    Up,
    #[default]
    Down,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CatalogGroupSort {
    Track(TrackSortSpec),
    Album([AlbumSortAttribute; 2]),
    Artist,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrackSortAttribute {
    Title(SortOrder),
    Artist(SortOrder),
    Album(SortOrder),
    AlbumReleaseDate(SortOrder),
    TrackNumber(SortOrder),
    Duration(SortOrder),
}

impl Default for TrackSortAttribute {
    fn default() -> Self {
        Self::Title(SortOrder::default())
    }
}

pub const DEFAULT_TRACK_SORT: TrackSortSpec = [
    TrackSortAttribute::Artist(SortOrder::Up),
    TrackSortAttribute::AlbumReleaseDate(SortOrder::Up),
    TrackSortAttribute::Album(SortOrder::Up),
    TrackSortAttribute::TrackNumber(SortOrder::Up),
];

pub const FALLBACK_TRACK_SORT: TrackSortSpec = [
    TrackSortAttribute::Title(SortOrder::Down),
    TrackSortAttribute::Artist(SortOrder::Down),
    TrackSortAttribute::AlbumReleaseDate(SortOrder::Down),
    TrackSortAttribute::TrackNumber(SortOrder::Down),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AlbumSortAttribute {
    Title(SortOrder),
    Artist(SortOrder),
    Year(SortOrder),
}

impl Default for AlbumSortAttribute {
    fn default() -> Self {
        Self::Title(SortOrder::default())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PlaybackState {
    #[default]
    Stopped,
    Playing,
    Paused,
}
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PlayerViewModel {
    pub track_id: Option<TrackId>,
    pub title: String,
    pub artist: String,
    pub album: Option<String>,
    pub state: PlaybackState,
    pub position_ms: u64,
    pub duration_ms: Option<u64>,
    pub artwork_path: Option<PathBuf>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CatalogViewModel {
    Tracks(TracksViewModel),
    Albums(AlbumsViewModel),
    Album(AlbumViewModel),
    Artists(ArtistsViewModel),
    Artist(ArtistViewModel),
}

impl Default for CatalogViewModel {
    fn default() -> Self {
        Self::Tracks(TracksViewModel::default())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TracksViewModel {
    pub total_count: usize,
    pub sort: TrackSortSpec,
    pub rows: Vec<TrackRowViewModel>,
    pub visible_range: Range<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrackRowViewModel {
    pub id: TrackId,
    pub title: String,
    pub artist: String,
    pub album: Option<String>,
    pub tag_ids: Vec<TagId>,
    pub artwork_path: Option<PathBuf>,
    pub duration_ms: Option<u64>,
    pub availability: TrackAvailability,
}
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct AlbumsViewModel {
    pub total_count: usize,
    pub sort: [AlbumSortAttribute; 2],
    pub rows: Vec<AlbumRowViewModel>,
    pub visible_range: Range<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AlbumViewModel {
    pub id: AlbumId,
    pub name: String,
    pub artist_name: String,
    pub artwork_path: Option<PathBuf>,
    pub tracks: Vec<TrackRowViewModel>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ArtistsViewModel {
    pub total_count: usize,
    pub rows: Vec<ArtistRowViewModel>,
    pub visible_range: Range<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArtistRowViewModel {
    pub id: ArtistId,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArtistViewModel {
    pub id: ArtistId,
    pub name: String,
    pub albums: Vec<AlbumViewModel>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TrackAvailability {
    Local(PathBuf),
    Downloading,
    Remote,
    Missing,
}

impl Default for TrackAvailability {
    fn default() -> Self {
        Self::Missing
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AlbumRowViewModel {
    pub id: AlbumId,
    pub title: String,
    pub artist: String,
    pub artwork_path: Option<PathBuf>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TracklistViewModel {
    pub total_count: usize,
    pub visible_range: Range<usize>,
    pub rows: Vec<TrackRowViewModel>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SearchBarViewModel {
    pub query: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TagsViewModel {
    pub tags: Vec<TagViewModel>,
    pub selected_tags: Option<Vec<TagId>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TagViewModel {
    pub id: TagId,
    pub name: String,
}

/// General, user-facing status. `last_error` is where failures of commands,
/// playback, imports and catalog work are reported.
///
/// Failures of replication flows (discovery, pairing, downloads) are reported
/// in `ReplicationViewModel::last_error` instead, next to the replication
/// progress they belong to. Each error is published in exactly one place.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct StatusViewModel {
    pub last_error: Option<String>,
    pub import: Option<ImportProgressViewModel>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportProgressViewModel {
    pub path: PathBuf,
    pub phase: ImportProgressPhase,
    pub completed: usize,
    pub total: Option<usize>,
    pub imported_tracks: usize,
    pub duplicate_paths: usize,
    pub ignored_paths: usize,
    pub failed_paths: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImportProgressPhase {
    Scanning,
    Committing,
    Finished,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ReplicationViewModel {
    pub is_discovering: bool,
    pub pairing_code: Option<String>,
    pub peers: Vec<PeerViewModel>,
    pub tasks: Vec<ReplicationTaskViewModel>,
    pub last_error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PeerViewModel {
    pub id: String,
    pub name: String,
    pub status: PeerStatus,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PeerStatus {
    #[default]
    Unknown,
    Available,
    Offline,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReplicationTaskViewModel {
    pub label: String,
    pub progress: Option<ProgressViewModel>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProgressViewModel {
    pub completed: u64,
    pub total: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LibraryInfoViewModel {
    pub device_name: String,
    pub device_id: String,
    pub library_name: String,
    pub database_path: PathBuf,
    pub files_path: PathBuf,
}

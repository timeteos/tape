use std::ops::Range;
use std::path::PathBuf;

use tape_core::{AlbumId, ArtistId, TagId, TrackId};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LibraryGroupBy {
    #[default]
    Track,
    Album,
    Artist,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TrackSortAttribute {
    #[default]
    Title,
    Artist,
    Album,
    Duration,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AlbumSortAttribute {
    #[default]
    Title,
    Artist,
    Year,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PlaybackState {
    #[default]
    Stopped,
    Playing,
    Paused,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct AppViewModel {
    pub player: Option<PlayerViewModel>,
    pub library: LibraryViewModel,
    pub tracklist: TracklistViewModel,
    pub search: SearchBarViewModel,
    pub tags: TagsViewModel,
    pub library_info: LibraryInfoViewModel,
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

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LibraryViewModel {
    pub group_by: LibraryGroupBy,
    pub visible_range: Range<usize>,
    pub tracks: Vec<TrackRowViewModel>,
    pub albums: Vec<AlbumViewModel>,
    pub artists: Vec<ArtistViewModel>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrackRowViewModel {
    pub id: TrackId,
    pub title: String,
    pub artist: String,
    pub album: Option<String>,
    pub duration_ms: Option<u64>,
    pub availability: TrackAvailability,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TrackAvailability {
    #[default]
    Local,
    Remote,
    Missing,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AlbumViewModel {
    pub id: Option<AlbumId>,
    pub title: String,
    pub artist: String,
    pub artwork_path: Option<PathBuf>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArtistViewModel {
    pub id: Option<ArtistId>,
    pub name: String,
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
    pub selected_tags: Vec<TagId>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TagViewModel {
    pub id: TagId,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct StatusViewModel {
    pub last_error: Option<String>,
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
    pub last_error: Option<String>,
    pub replication: ReplicationViewModel,
}

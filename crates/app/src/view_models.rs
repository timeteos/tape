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
    Year(SortOrder),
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
    TrackSortAttribute::Year(SortOrder::Up),
    TrackSortAttribute::Album(SortOrder::Up),
    TrackSortAttribute::TrackNumber(SortOrder::Up),
];

pub const FALLBACK_TRACK_SORT: TrackSortSpec = [
    TrackSortAttribute::Title(SortOrder::Down),
    TrackSortAttribute::Artist(SortOrder::Down),
    TrackSortAttribute::Year(SortOrder::Down),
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

/// Same value as `[AlbumSortAttribute::default(); 2]`.
pub const DEFAULT_ALBUM_SORT: [AlbumSortAttribute; 2] = [
    AlbumSortAttribute::Title(SortOrder::Down),
    AlbumSortAttribute::Title(SortOrder::Down),
];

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

/// Totals over all the tracks of a listing, not only its loaded rows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ListingTotals {
    /// Of the tracks whose length is known.
    pub duration_seconds: u64,
    /// The audio files on this device.
    pub downloaded_bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TracksViewModel {
    pub total_count: usize,
    pub totals: ListingTotals,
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
    pub artwork_path: Option<PathBuf>,
    pub duration_ms: Option<u64>,
    pub availability: TrackAvailability,
    /// The other members that reported having the audio file. A report says
    /// what a member has, not that it can be downloaded.
    pub reported_on: Vec<FileHolder>,
}

/// A member that reported having a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileHolder {
    /// Its device id in this library: `DeviceViewModel::id`.
    pub device_id: String,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct AlbumsViewModel {
    pub total_count: usize,
    /// The library has no track at all. No album is not enough to tell:
    /// this listing leaves out the tracks without an album.
    pub library_is_empty: bool,
    pub totals: ListingTotals,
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
    pub totals: ListingTotals,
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

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum TrackAvailability {
    /// The audio file is on this device.
    Local(PathBuf),
    /// The track is in the catalog, but its audio file is not on this
    /// device: it can be downloaded.
    Remote,
    /// Its audio file was on this device and is not any more (deleted,
    /// moved, a disk unplugged): a problem to show.
    #[default]
    Missing,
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
    /// The tape position of the current track, if there is one. Rows before
    /// it are history, rows after it are upcoming.
    pub head: Option<usize>,
    /// The user's queue: tracks added with "play next" / "add to queue", in
    /// the order they will play, before the upcoming tape. Capped like
    /// `rows`.
    pub added: Vec<TrackRowViewModel>,
    /// How many tracks are queued in all (`added` may be capped).
    pub added_count: usize,
}

/// The tags of the track a menu shows, as asked by `LoadTrackTags`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TrackTagsViewModel {
    pub track_id: Option<TrackId>,
    pub tag_ids: Vec<TagId>,
}

/// What a search palette shows for the text typed: the answer to `query`,
/// each section ranked best first. A frontend ignores an answer whose
/// `query` is not what is typed now.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SearchPaletteViewModel {
    pub query: String,
    pub artists: Vec<SearchArtistViewModel>,
    pub albums: Vec<SearchAlbumViewModel>,
    pub tracks: Vec<SearchTrackViewModel>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchArtistViewModel {
    pub id: ArtistId,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchAlbumViewModel {
    pub id: AlbumId,
    pub title: String,
    /// The album artist, or the artist when there is none.
    pub artist: String,
    pub artwork_path: Option<PathBuf>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchTrackViewModel {
    pub id: TrackId,
    pub title: String,
    pub artist: String,
    pub artist_id: ArtistId,
    pub album_id: Option<AlbumId>,
    /// The track's cover, or its album's.
    pub artwork_path: Option<PathBuf>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TagsViewModel {
    pub tags: Vec<TagViewModel>,
    pub selected_tags: Option<Vec<TagId>>,
    /// Whether the catalog shows only what is on this device.
    pub local_only: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TagViewModel {
    pub id: TagId,
    pub name: String,
}

/// General, user-facing status. `last_error` is where failures of commands,
/// playback, imports and catalog work are reported.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct StatusViewModel {
    pub notification_preferences: crate::NotificationPreferences,
    pub notification_permission: crate::NotificationPermission,
    pub notification_permission_pending: bool,
    pub last_error: Option<String>,
    /// Whether this device can import (ADR 0006): desktop can, mobile not.
    pub can_import: bool,
    /// The import running, or the last one.
    pub import: Option<ImportProgressViewModel>,
}

/// An import: "312 of 4,000 files". It runs in the background; nothing
/// waits for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportProgressViewModel {
    pub path: PathBuf,
    pub phase: ImportProgressPhase,
    /// Files found that may be audio; `None` while they are looked for.
    pub total: Option<usize>,
    /// Files dealt with so far, whatever came of them.
    pub done: usize,
    /// New tracks written to the library.
    pub imported: usize,
    /// Files whose track the library has already.
    pub already_there: usize,
    /// Files in a format that is not supported.
    pub unsupported: usize,
    /// Files that could not be read or written.
    pub failed: usize,
    /// Why files were not imported (the first 100): the file, the reason.
    pub problems: Vec<(PathBuf, String)>,
    /// Imports asked for that wait for this one to end.
    pub waiting: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImportProgressPhase {
    /// Looking for the files.
    Listing,
    Importing,
    Finished,
    /// Stopped by the user; what was imported stays.
    Cancelled,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LibraryInfoViewModel {
    pub device_name: String,
    pub device_id: String,
    pub library_name: String,
    pub database_path: PathBuf,
    pub files_path: PathBuf,
    /// The members of the library, by name.
    pub devices: Vec<DeviceViewModel>,
    /// The pairing code to show while an invitation is open (`XXXX-XXXX-XXXX`).
    pub invitation_code: Option<String>,
    /// The latest news about devices ("Phone joined the library").
    pub devices_message: Option<String>,
    /// Files being downloaded from other devices.
    pub downloads: DownloadsViewModel,
}

/// The current batch of downloads: "12 of 40 files". Counts files of the
/// batch (audio and covers); a new batch starts when files are requested
/// while nothing is downloading.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DownloadsViewModel {
    pub waiting: usize,
    pub running: usize,
    /// Downloaded, or already here.
    pub done: usize,
    pub failed: usize,
    pub bytes_total: u64,
    pub bytes_done: u64,
    /// Why the latest failed files failed, the most recent last.
    pub failures: Vec<String>,
    /// About the last request ("Nothing to download").
    pub message: Option<String>,
}

/// A member of the library.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceViewModel {
    /// Its device id in this library (to remove it).
    pub id: String,
    /// The device on the network: what syncing is reported by.
    pub peer: String,
    pub name: String,
    pub this_device: bool,
    /// Syncing with it; nothing for this device.
    pub sync: DeviceSyncViewModel,
}

/// Where syncing with a device stands. Updated page by page while a sync
/// runs.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DeviceSyncViewModel {
    /// A sync is running.
    pub progress: Option<SyncProgressViewModel>,
    /// When the last successful sync ended, in ms since the Unix epoch.
    pub last_synced_at_ms: Option<u64>,
    /// What went wrong with the last attempt, or what it found wrong.
    pub problem: Option<SyncProblem>,
}

/// Operations exchanged so far in a running sync, and how many there are
/// to exchange. `to_send` is known once receiving is done.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SyncProgressViewModel {
    pub received: u64,
    pub to_receive: u64,
    pub sent: u64,
    pub to_send: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SyncProblem {
    /// Not found at any known address (off, asleep, on another network).
    Unreachable,
    /// The sync took too long and was stopped.
    Interrupted,
    /// The device runs but does not have this library open (syncing only
    /// happens for the open library).
    LibraryNotOpen,
    /// Some operations were held back because a clock is more than a day
    /// ahead, this device's or another's (ADR 0001): the user
    /// should check the date of their devices.
    ClockAhead,
    /// Anything else, as a message.
    Failed(String),
}

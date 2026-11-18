use std::ops::Range;
use std::path::PathBuf;

pub use tape_catalog::{CollectionFiles, CollectionKind, SortValue, StoredCollection};
use tape_core::{AlbumId, ArtistId, BlobId, TagId, TrackId};
/// The position in the playing track, so frontends do not depend on
/// tape-player for it.
pub use tape_player::Position;

/// A sort: three keys, none repeated; each breaks the ties of those before.
pub type TrackSortSpec = [SortBy<TrackSortKey>; 3];
pub type AlbumSortSpec = [SortBy<AlbumSortKey>; 3];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SortOrder {
    Up,
    #[default]
    Down,
}

/// One key of a sort and its direction.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SortBy<K> {
    pub key: K,
    pub order: SortOrder,
}

impl<K: Copy + PartialEq> SortBy<K> {
    /// What a click on the column of `key` asks for: its order flipped if it
    /// is what `sort` sorts by first, A to Z otherwise.
    pub fn clicked(sort: &[SortBy<K>], key: K) -> Self {
        let order = match sort.first() {
            Some(first) if first.key == key && first.order == SortOrder::Up => SortOrder::Down,
            _ => SortOrder::Up,
        };
        Self { key, order }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrackSortKey {
    /// The order of a tag's tracks; only for a selection of exactly one tag.
    /// Never reversed: it is the order the user arranged, and the one its
    /// rows are dragged in.
    TagOrder,
    Title,
    Artist,
    Album,
    Year,
    TrackNumber,
    Duration,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AlbumSortKey {
    Title,
    Artist,
    Year,
}

/// `SortOrder::Up` is A to Z.
fn ascending<K>(keys: [K; 3]) -> [SortBy<K>; 3] {
    keys.map(|key| SortBy {
        key,
        order: SortOrder::Up,
    })
}

/// The tracks of an album then come in their order: the listing ends every
/// sort by the track number.
pub fn default_track_sort() -> TrackSortSpec {
    use TrackSortKey::*;
    ascending([Artist, Year, Album])
}

/// What a selection of one tag shows when it never showed tracks before.
pub fn tag_track_sort() -> TrackSortSpec {
    use TrackSortKey::*;
    ascending([TagOrder, Artist, Year])
}

pub fn default_album_sort() -> AlbumSortSpec {
    use AlbumSortKey::*;
    ascending([Artist, Year, Title])
}

/// The most rows one view holds, whatever range is asked.
pub const MAX_ROWS: usize = 1024;

/// The most ticks a rail has.
pub const RAIL_TICKS: usize = 64;

/// `sort`, with `first` ahead of it: its key leaves the place it had, or the
/// last key goes. The previous order breaks ties.
pub(crate) fn sort_first<K: Copy + PartialEq>(
    first: SortBy<K>,
    sort: &[SortBy<K>; 3],
) -> [SortBy<K>; 3] {
    let mut sort = *sort;
    let at = sort.iter().position(|by| by.key == first.key).unwrap_or(2);
    sort[..=at].rotate_right(1);
    sort[0] = first;
    sort
}

/// A catalog length in seconds, as view models show it: milliseconds.
pub(crate) fn duration_ms(duration_seconds: Option<u32>) -> Option<u64> {
    duration_seconds.map(|seconds| u64::from(seconds) * 1_000)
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
    /// The position in the current track.
    pub position: Position,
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

/// What lies along a whole listing, not only its loaded rows (ADR 0012):
/// the value of its first sort key at evenly spaced rows. Tick `i` is row
/// `i * step`. There are at most [`RAIL_TICKS`] ticks: `step` is
/// `ceil(total_count / RAIL_TICKS)`, and 1 for an empty listing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListingRail {
    pub step: usize,
    /// `None`: the row has no value (a year that is not known), or the sort
    /// has none (track number, tag order).
    pub ticks: Vec<Option<SortValue>>,
}

impl Default for ListingRail {
    fn default() -> Self {
        Self {
            step: 1,
            ticks: Vec::new(),
        }
    }
}

/// What narrows a listing. With its kind, it names the view shown.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ListingFilter {
    /// The tag selection, sorted; `None`: the whole library.
    pub tags: Option<Vec<TagId>>,
    pub local_only: bool,
}

impl Default for TracksViewModel {
    fn default() -> Self {
        Self {
            filter: ListingFilter::default(),
            total_count: 0,
            totals: ListingTotals::default(),
            sort: default_track_sort(),
            rail: ListingRail::default(),
            rows: Default::default(),
            visible_range: 0..0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TracksViewModel {
    pub filter: ListingFilter,
    pub total_count: usize,
    pub totals: ListingTotals,
    pub sort: TrackSortSpec,
    pub rail: ListingRail,
    /// Shared: a view keeps them while it draws, and frames draw often.
    pub rows: std::sync::Arc<[TrackRowViewModel]>,
    pub visible_range: Range<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrackRowViewModel {
    pub id: TrackId,
    pub title: String,
    pub artist: String,
    pub album: Option<String>,
    pub track_number: Option<u32>,
    pub disc_number: Option<u32>,
    pub year: Option<u32>,
    pub artwork_path: Option<PathBuf>,
    pub duration_ms: Option<u64>,
    /// The audio file:[`DownloadsViewModel::running`] has its bytes while it
    /// downloads (rows are not published again for each byte).
    pub blob: Option<BlobId>,
    pub file: FileStatus,
    /// The other members that reported having the audio file, when it is
    /// not on this device (`Remote` or `Missing`; empty otherwise). A report
    /// says what a member has, not that it can be downloaded.
    pub reported_on: Vec<FileHolder>,
}

/// A member that reported having a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileHolder {
    /// Its device id in this library: `DeviceViewModel::id`.
    pub device_id: String,
    pub name: String,
}

impl Default for AlbumsViewModel {
    fn default() -> Self {
        Self {
            filter: ListingFilter::default(),
            total_count: 0,
            library_is_empty: false,
            totals: ListingTotals::default(),
            sort: default_album_sort(),
            rail: ListingRail::default(),
            rows: Default::default(),
            visible_range: 0..0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AlbumsViewModel {
    pub filter: ListingFilter,
    pub total_count: usize,
    /// The library has no tracks at all, independent of the listing filter.
    pub library_is_empty: bool,
    pub totals: ListingTotals,
    pub sort: AlbumSortSpec,
    pub rail: ListingRail,
    /// Shared: a view keeps them while it draws, and frames draw often.
    pub rows: std::sync::Arc<[AlbumRowViewModel]>,
    pub visible_range: Range<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AlbumViewModel {
    pub id: AlbumId,
    pub name: String,
    pub artist_name: String,
    pub year: Option<u32>,
    pub artwork_path: Option<PathBuf>,
    /// All its tracks', not only the rows loaded.
    pub files: CollectionFiles,
    pub tracks: Vec<TrackRowViewModel>,
    /// Empty for an album of one disc.
    pub discs: Vec<AlbumDiscViewModel>,
}

/// One disc of an album of several.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AlbumDiscViewModel {
    /// `None`: its tracks have no disc number.
    pub number: Option<u32>,
    /// Its tracks, in `AlbumViewModel::tracks`.
    pub tracks: Range<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ArtistsViewModel {
    pub filter: ListingFilter,
    pub total_count: usize,
    pub totals: ListingTotals,
    pub rail: ListingRail,
    /// Shared: a view keeps them while it draws, and frames draw often.
    pub rows: std::sync::Arc<[ArtistRowViewModel]>,
    pub visible_range: Range<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArtistRowViewModel {
    pub id: ArtistId,
    pub name: String,
    /// The audio files of the tracks it is the artist of.
    pub files: CollectionFiles,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArtistViewModel {
    pub id: ArtistId,
    pub name: String,
    /// All its tracks', not only the rows loaded.
    pub files: CollectionFiles,
    pub albums: Vec<AlbumViewModel>,
}

/// A track's audio file on this device (ADR 0005). The same for both apps.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileStatus {
    /// The audio file is on this device.
    Local(PathBuf),
    /// Being downloaded (or queued for it): [`DownloadsViewModel::running`]
    /// has its bytes once it runs.
    Downloading,
    /// Its download failed in this session; why.
    Failed(String),
    /// Not on this device: it can be downloaded (from a member that has it).
    Remote,
    /// Its audio file was on this device and is not any more (deleted,
    /// moved, a disk unplugged): a problem to show. Downloading the track
    /// fetches it again.
    Missing,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AlbumRowViewModel {
    pub id: AlbumId,
    pub title: String,
    pub artist: String,
    pub year: Option<u32>,
    pub artwork_path: Option<PathBuf>,
    /// All its tracks', whatever the listing's filter.
    pub files: CollectionFiles,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TracklistViewModel {
    /// A pending replacement; frontends must ask before sending its answer.
    pub replacement: Option<u64>,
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
    pub added_range: Range<usize>,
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
    pub album_id: AlbumId,
    /// The track's cover, or its album's.
    pub artwork_path: Option<PathBuf>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TagsViewModel {
    pub tags: Vec<TagViewModel>,
    pub selected_tags: Option<Vec<TagId>>,
    /// Whether the catalog shows only what is on this device.
    pub local_only: bool,
    /// The audio files of the whole library.
    pub library_files: CollectionFiles,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TagViewModel {
    pub description: Option<String>,
    pub image_path: Option<PathBuf>,
    /// The image may exist in the catalog before its local download finishes.
    pub has_image: bool,
    pub id: TagId,
    pub name: String,
    /// The audio files of the tracks carrying it.
    pub files: CollectionFiles,
}

/// General, user-facing status. `last_error` is where failures of commands,
/// playback, imports and catalog work are reported.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct StatusViewModel {
    pub notification_preferences: crate::NotificationPreferences,
    pub notification_permission: crate::NotificationPermission,
    pub notification_permission_pending: bool,
    pub last_error: Option<crate::AppError>,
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
}

/// The device's downloads, for the top bar and its overview: files (audio
/// and covers) left and done since the queue was last empty, the running
/// ones, this session's failures. Published a few times a second at most.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DownloadsViewModel {
    /// Files remain, or failures the user has not dismissed
    /// (`ClearDownloadFailures`): the top bar shows the downloads.
    pub active: bool,
    pub remaining: usize,
    pub remaining_bytes: u64,
    pub done: usize,
    pub done_bytes: u64,
    pub running: Vec<RunningFile>,
    /// The latest failures, the most recent last.
    pub failures: Vec<FailedFile>,
    /// Why nothing is downloaded any more (a full disk); downloading again
    /// resumes.
    pub paused: Option<String>,
    /// About the last request ("Nothing to download"), or the last removal.
    pub message: Option<String>,
}

/// A file being downloaded: bytes received of its size.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunningFile {
    pub blob: BlobId,
    /// Its track's title (a cover: its album's).
    pub title: String,
    pub received: u64,
    pub size: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FailedFile {
    pub blob: BlobId,
    pub title: String,
    pub reason: String,
}

/// What `Download` of a scope would fetch (`TapeApp::plan_download`): the
/// tracks whose audio file is neither here nor being downloaded.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct DownloadPlan {
    pub tracks: u32,
    pub bytes: u64,
    /// The space left where files go, if it can be read. A download that
    /// does not fit is refused.
    pub free_bytes: Option<u64>,
}

/// What `DeleteFiles` of a scope would delete (`TapeApp::plan_removal`), to
/// confirm it: the tracks whose file this device reported having.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RemovalPlan {
    /// All the tracks of the scope, whether their file is here or not: what
    /// `DeleteTracks` deletes.
    pub scope_tracks: u32,
    pub tracks: u32,
    pub bytes: u64,
    /// Of them, those no other member reported having: their file may not
    /// be downloaded again. Deleted all the same.
    pub last_copies: u32,
    /// The track playing, if it is in the scope: its file is kept.
    pub playing: Option<TrackId>,
}

/// What the library has on this device (`TapeApp::storage`), to free space.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct StorageViewModel {
    /// The library's audio files; those here are what removing all frees.
    pub library: CollectionFiles,
    /// The disk files go to, if its space can be read.
    pub free_bytes: Option<u64>,
    pub total_bytes: Option<u64>,
    /// The albums, artists or tags with files here, the largest first.
    pub collections: Vec<StoredCollection>,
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

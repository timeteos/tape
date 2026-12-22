use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub use tape_catalog::{
    CollectionFiles, CollectionKind, ListingTotals, SortValue, StoredCollection,
};
pub use tape_core::lyrics::{LyricCue, LyricTimeUnit, TimedLyrics};
use tape_core::{
    AlbumId, AlbumSort, AlbumSortOrder, ArtistId, ArtistLink, BlobId, LibraryId, SortOrder, TagId,
    TrackId, TrackSort, TrackSortOrder,
};
/// The position in the playing track, so frontends do not depend on
/// tape-player for it.
pub use tape_player::Position;
pub use tape_storage::ImageSize;

/// A cover's files on this device, to draw it at any size.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Artwork {
    /// Its thumbnails by edge in pixels, smallest first: the thumbnail's
    /// shorter side. Only those smaller than the cover exist.
    pub thumbnails: Vec<(u32, PathBuf)>,
    /// The cover itself, when it is on this device.
    pub original: Option<PathBuf>,
    /// The cover's size in pixels, as the device stored it.
    pub size: ImageSize,
}

impl Artwork {
    /// The file to draw the cover with its shorter side `edge` device pixels
    /// long (a cropping frame's side): the smallest
    /// thumbnail at least that big, else the original, else the largest
    /// thumbnail.
    pub fn path(&self, edge: u32) -> Option<&Path> {
        self.thumbnails
            .iter()
            .find(|(thumbnail, _)| *thumbnail >= edge)
            .map(|(_, path)| path)
            .or(self.original.as_ref())
            .or(self.thumbnails.last().map(|(_, path)| path))
            .map(PathBuf::as_path)
    }
}

/// The edge to ask [`Artwork::path`] for when the file goes to the system
/// (notifications, media controls, widgets), which draws the cover at a size
/// this app does not know.
pub const SYSTEM_ARTWORK_EDGE: u32 = 256;

/// Track sort keys, each breaking ties left by the preceding keys.
pub type TrackSortSpec = [TrackSortOrder; 4];
pub type AlbumSortSpec = [AlbumSortOrder; 3];

/// Flip the direction of the first key on a repeat click. New keys ascend.
pub fn clicked_sort<K: Copy + PartialEq>(sort: &[SortOrder<K>], key: K) -> SortOrder<K> {
    SortOrder::new(
        key,
        !sort
            .first()
            .is_some_and(|first| first.sort == key && first.ascending),
    )
}

fn ascending<K, const N: usize>(keys: [K; N]) -> [SortOrder<K>; N] {
    keys.map(|key| SortOrder::new(key, true))
}

pub fn default_track_sort() -> TrackSortSpec {
    use TrackSort::*;
    ascending([Artist, AlbumYear, Album, TrackNumber])
}

/// What a selection of one tag shows when it never showed tracks before.
pub fn tag_track_sort() -> TrackSortSpec {
    use TrackSort::*;
    ascending([TagOrder, Artist, Year, TrackNumber])
}

pub fn default_album_sort() -> AlbumSortSpec {
    use AlbumSort::*;
    ascending([Artist, Year, ArtistName])
}

/// The most rows one view holds, whatever range is asked.
pub const MAX_ROWS: usize = 1024;

/// The most ticks a rail has.
pub const RAIL_TICKS: usize = 50;

/// `sort`, with `first` ahead of it: its key leaves the place it had, or the
/// last key goes. The previous order breaks ties.
pub(crate) fn sort_first<K: Copy + PartialEq, const N: usize>(
    first: SortOrder<K>,
    sort: &[SortOrder<K>; N],
) -> [SortOrder<K>; N] {
    let mut sort = *sort;
    let at = sort
        .iter()
        .position(|by| by.sort == first.sort)
        .unwrap_or(N - 1);
    sort[..=at].rotate_right(1);
    sort[0] = first;
    sort
}

/// Keep track number available to break ties when choosing a new sort key.
pub(crate) fn track_sort_first(first: TrackSortOrder, sort: &TrackSortSpec) -> TrackSortSpec {
    let [a, b, c, last] = *sort;
    if last.sort == TrackSort::TrackNumber && first.sort != last.sort {
        let [a, b, c] = sort_first(first, &[a, b, c]);
        [a, b, c, last]
    } else {
        sort_first(first, sort)
    }
}

/// A catalog length in seconds, as view models show it: milliseconds.
pub(crate) fn duration_ms(duration_seconds: u32) -> u64 {
    u64::from(duration_seconds) * 1_000
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub enum PlaybackState {
    #[default]
    Stopped,
    Playing,
    Paused,
}
/// Embedded lyrics of a track. At least one form has displayable text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrackLyrics {
    pub plain: Option<String>,
    pub timed: Option<TimedLyrics>,
}

impl TrackLyrics {
    /// Returns `Some` when at least one stored form has non-whitespace text.
    pub fn from_stored(plain: Option<String>, timed: Option<TimedLyrics>) -> Option<Self> {
        let plain = plain.filter(|text| !text.trim().is_empty());
        let timed =
            timed.filter(|lyrics| lyrics.cues.iter().any(|cue| !cue.text.trim().is_empty()));
        (plain.is_some() || timed.is_some()).then_some(Self { plain, timed })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PlayerViewModel {
    /// Version of the loaded track occurrence (ADR 0015).
    pub version: crate::PlayerVersion,
    pub track_id: Option<TrackId>,
    pub title: String,
    /// Its artists, as [`tape_core::TrackArtists::display`] writes them.
    pub artist: String,
    /// The pages of its artists, in order.
    pub artists: Vec<ArtistLink>,
    pub album: Option<String>,
    /// The album's page.
    pub album_id: Option<AlbumId>,
    pub state: PlaybackState,
    /// The position in the current track.
    pub position: Position,
    pub duration_ms: Option<u64>,
    pub artwork: Option<Artwork>,
    /// The audio file's properties, when this device can read them.
    pub audio: Option<tape_core::import::AudioProperties>,
    /// Embedded lyrics of the current track, when present.
    pub lyrics: Option<Arc<TrackLyrics>>,
}

impl PlayerViewModel {
    pub fn has_lyrics(&self) -> bool {
        self.lyrics.is_some()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CatalogViewModel {
    Home(HomeViewModel),
    Tracks(TracksViewModel),
    Albums(AlbumsViewModel),
    Artists(ArtistsViewModel),
}

/// The album or artist on top of the stack shown, loaded (ADR 0016).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Detail {
    pub entry: crate::EntryId,
    pub item: DetailViewModel,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DetailViewModel {
    Album(AlbumViewModel),
    Artist(ArtistViewModel),
}

impl DetailViewModel {
    pub fn page(&self) -> crate::Page {
        match self {
            Self::Album(album) => crate::Page::Album(album.id.clone()),
            Self::Artist(artist) => crate::Page::Artist(artist.id.clone()),
        }
    }

    pub fn name(&self) -> &str {
        match self {
            Self::Album(album) => &album.name,
            Self::Artist(artist) => &artist.name,
        }
    }

    pub fn tracks(&self) -> impl Iterator<Item = &TrackRowViewModel> {
        let albums = match self {
            Self::Album(album) => std::slice::from_ref(album),
            Self::Artist(artist) => artist.albums.as_slice(),
        };
        albums.iter().flat_map(|album| &album.tracks)
    }
}

/// The most items each section of the home page has: enough to fill two
/// lines of the widest window.
pub const HOME_ITEMS: u32 = 40;

/// The home page: what was played, imported and tagged lately, over the
/// whole library.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HomeViewModel {
    pub availability: Option<Arc<tape_catalog::ReportedAvailability>>,
    pub version: crate::CatalogVersion,
    /// Newest first, at most [`HOME_ITEMS`].
    pub played: Vec<PlayedViewModel>,
    /// Albums whose first track was imported last, newest first.
    pub added: Vec<DatedAlbumViewModel>,
    /// The albums listened to a lot but not lately, the most listened first;
    /// `at_ms` is their last play.
    pub forgotten: Vec<DatedAlbumViewModel>,
    /// Tags most recently added to, first.
    pub tags: Vec<TagViewModel>,
    /// Nothing in the library at all (the UI then shows its empty screen).
    pub library_is_empty: bool,
}

/// An album, artist or tag played (`RecordPlayIntent`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlayedViewModel {
    /// Milliseconds since the epoch.
    pub at_ms: i64,
    pub item: PlayedItem,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlayedItem {
    Album(AlbumRowViewModel),
    Artist(PlayedArtistViewModel),
    Tag(TagViewModel),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlayedArtistViewModel {
    pub id: ArtistId,
    pub name: String,
    /// The cover of the artist's most recent album.
    pub artwork: Option<Artwork>,
    /// The audio files of the artist's tracks.
    pub files: CollectionFiles,
}

/// An album and the time that put it on the home page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DatedAlbumViewModel {
    /// Milliseconds since the epoch.
    pub at_ms: i64,
    pub album: AlbumRowViewModel,
}

impl Default for CatalogViewModel {
    fn default() -> Self {
        Self::Tracks(TracksViewModel::default())
    }
}

impl CatalogViewModel {
    /// Detail pages follow the device selected on the underlying screen.
    pub fn availability(&self) -> Option<&tape_catalog::ReportedAvailability> {
        match self {
            Self::Home(home) => home.availability.as_deref(),
            _ => self.listing()?.availability.as_deref(),
        }
    }

    /// Version of the catalog state that produced this view (ADR 0015).
    pub fn version(&self) -> crate::CatalogVersion {
        match self {
            Self::Home(view) => view.version,
            Self::Tracks(view) => view.window.metadata.version,
            Self::Albums(view) => view.window.metadata.version,
            Self::Artists(view) => view.window.metadata.version,
        }
    }

    pub fn listing(&self) -> Option<&ListingMetadata> {
        match self {
            Self::Tracks(view) => Some(&view.window.metadata),
            Self::Albums(view) => Some(&view.window.metadata),
            Self::Artists(view) => Some(&view.window.metadata),
            Self::Home(_) => None,
        }
    }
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

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ListingMetadata {
    /// Display only. File actions and playback continue to use local storage.
    pub availability: Option<Arc<tape_catalog::ReportedAvailability>>,
    /// Version of the catalog state that produced this listing (ADR 0015).
    pub version: crate::CatalogVersion,
    pub request: crate::RequestType,
    pub local_only: bool,
    pub total_count: usize,
    pub totals: ListingTotals,
    pub rail: ListingRail,
    pub visible_range: Range<usize>,
}

/// A preloaded row at its absolute index in the current listing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RailRow<Row> {
    pub index: usize,
    pub row: Row,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListingWindow<Row> {
    pub metadata: ListingMetadata,
    pub rows: Arc<[Row]>,
    pub rail_rows: Arc<[RailRow<Row>]>,
}

impl<Row> ListingWindow<Row> {
    pub fn row_at(&self, index: usize) -> Option<&Row> {
        index
            .checked_sub(self.metadata.visible_range.start)
            .and_then(|offset| self.rows.get(offset))
            .or_else(|| {
                self.rail_rows
                    .binary_search_by_key(&index, |sample| sample.index)
                    .ok()
                    .map(|offset| &self.rail_rows[offset].row)
            })
    }
}

impl<Row> Default for ListingWindow<Row> {
    fn default() -> Self {
        Self {
            metadata: ListingMetadata::default(),
            rows: Arc::default(),
            rail_rows: Arc::default(),
        }
    }
}

impl Default for TracksViewModel {
    fn default() -> Self {
        Self {
            window: ListingWindow::default(),
            sort: default_track_sort(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TracksViewModel {
    pub window: ListingWindow<TrackRowViewModel>,
    pub sort: TrackSortSpec,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrackRowViewModel {
    pub id: TrackId,
    pub title: String,
    /// In a track list, the album credit (the album artist, else the first
    /// artist), then the track's other artists: "A", "A, B & C", or
    /// "Various Artists · B" when the credit is not one of them. It starts
    /// with the name lists sort by. In the queue, all the artists.
    pub artist: String,
    /// The track's artists as album and artist pages show them, joined as
    /// in the player ("B, A & C"); "" when the album credit is the only one.
    /// Empty in the queue.
    pub artist_line: String,
    /// The credit's page; `None` for a track the catalog no longer has.
    pub artist_id: Option<ArtistId>,
    /// The pages of all the track's artists, in order.
    pub artists: Vec<ArtistLink>,
    pub album: Option<String>,
    /// The album's page; `None` for a track the catalog no longer has.
    pub album_id: Option<AlbumId>,
    pub track_number: Option<u32>,
    pub disc_number: Option<u32>,
    pub year: Option<u32>,
    pub artwork: Option<Artwork>,
    pub duration_ms: Option<u64>,
    pub listen_count: u64,
    /// The Elo rating; `None` until its first duel.
    pub rating: Option<u16>,
    /// The audio file's size.
    pub size_bytes: Option<u64>,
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
            window: ListingWindow::default(),
            library_is_empty: false,
            sort: default_album_sort(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AlbumsViewModel {
    pub window: ListingWindow<AlbumRowViewModel>,
    /// The library has no tracks at all, independent of the listing filter.
    pub library_is_empty: bool,
    pub sort: AlbumSortSpec,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AlbumViewModel {
    pub id: AlbumId,
    pub name: String,
    pub artist_name: String,
    /// The artist's page; `None` for an album the catalog no longer has.
    pub artist_id: Option<ArtistId>,
    pub year: Option<u32>,
    pub artwork: Option<Artwork>,
    /// The blob `artwork` is the cover of.
    pub cover: Option<BlobId>,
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
    pub window: ListingWindow<ArtistRowViewModel>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArtistRowViewModel {
    pub id: ArtistId,
    pub name: String,
    pub artwork: Option<Artwork>,
    /// The audio files of the tracks it is the artist of.
    pub files: CollectionFiles,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArtistViewModel {
    pub id: ArtistId,
    pub name: String,
    /// Default artist photo blob (lists + fallback).
    pub image: Option<BlobId>,
    /// The default artist photo's files.
    pub avatar_artwork: Option<Artwork>,
    /// Optional larger header photo blob for the artist view.
    pub banner: Option<BlobId>,
    /// The optional header photo's files.
    pub banner_artwork: Option<Artwork>,
    /// All its tracks', not only the rows loaded.
    pub files: CollectionFiles,
    pub albums: Vec<AlbumViewModel>,
}

impl ArtistViewModel {
    /// The artist view's image: the header photo when one is set (even when
    /// its files are not on this device), else the default photo.
    pub fn artwork(&self) -> Option<&Artwork> {
        if self.banner.is_some() {
            self.banner_artwork.as_ref()
        } else {
            self.avatar_artwork.as_ref()
        }
    }
}

/// A track's audio file on this device (ADR 0005). The same for both apps.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileStatus {
    /// The audio file is on this device.
    Local(PathBuf),
    /// Requested and queued: waiting for the transfer to start.
    Pending,
    /// Being downloaded: [`DownloadsViewModel::running`] has its bytes once
    /// they arrive.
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
    pub artwork: Option<Artwork>,
    /// All its tracks', whatever the listing's filter.
    pub files: CollectionFiles,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TracklistViewModel {
    /// Version of the tracklist structure that produced this view (ADR 0015).
    pub version: crate::TracklistVersion,
    /// A pending replacement; frontends must ask before sending its answer.
    pub replacement: Option<u64>,
    pub total_count: usize,
    pub visible_range: Range<usize>,
    pub rows: Vec<TrackRowViewModel>,
    /// Each row's entry: an id of its own, kept as the entry moves, unlike
    /// its position, and told apart from another entry of the same track.
    pub entries: Vec<u64>,
    /// The tape position of the current track, if there is one. Rows before
    /// it are history, rows after it are Queue followed by Next up.
    pub head: Option<usize>,
    /// Number of entries in Queue (`head + 1 .. head + 1 + queue_len`).
    pub queue_len: usize,
    /// Current repeat mode of the tracklist.
    pub repeat: crate::Repeat,
}

impl TracklistViewModel {
    /// Tracks still to come (Queue and Next up), excluding the current track
    /// and history.
    pub fn remaining_count(&self) -> usize {
        self.total_count
            .saturating_sub(self.head.map_or(0, |head| head + 1))
    }
}

/// The tags of the track a menu shows, as asked by `LoadTrackTags`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TrackTagsViewModel {
    pub track_id: Option<TrackId>,
    pub tag_ids: Vec<TagId>,
}

/// What a search palette shows for the text typed: the answer to `query`,
/// artists, albums and tracks merged in one score-ordered list, plus this
/// device's recent clicked search items for when no text is typed. A frontend
/// ignores an answer whose `query` is not what is typed now.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SearchPaletteViewModel {
    pub query: String,
    pub results: Vec<SearchResultViewModel>,
    /// Recently clicked search items on this device, newest first.
    pub history: Vec<SearchResultViewModel>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SearchResultViewModel {
    Artist(SearchArtistViewModel),
    Album(SearchAlbumViewModel),
    Track(SearchTrackViewModel),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchArtistViewModel {
    pub id: ArtistId,
    pub name: String,
    pub artwork: Option<Artwork>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchAlbumViewModel {
    pub playable_on: Option<tape_core::ops::DeviceId>,
    pub id: AlbumId,
    pub title: String,
    /// The album artist, or the artist when there is none.
    pub artist: String,
    pub year: Option<u32>,
    pub artwork: Option<Artwork>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchTrackViewModel {
    pub playable_on: Option<tape_core::ops::DeviceId>,
    pub id: TrackId,
    pub title: String,
    /// Its artists, as [`tape_core::TrackArtists::display`] writes them.
    pub artist: String,
    /// The pages of its artists, in order.
    pub artists: Vec<ArtistLink>,
    pub album_id: AlbumId,
    pub album: Option<String>,
    pub duration_seconds: u32,
    /// The track's cover, or its album's.
    pub artwork: Option<Artwork>,
    /// Its audio file is on this device: it can be queued.
    pub local: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TagsViewModel {
    pub reported: Option<(
        tape_core::ops::DeviceId,
        std::collections::HashMap<TagId, u32>,
    )>,
    pub tags: Vec<TagViewModel>,
    pub request: crate::RequestType,
    pub local_only: bool,
    /// The audio files of the whole library.
    pub library_files: CollectionFiles,
    /// The audio files automatic downloads keep on this device, a track in
    /// two kept tags counted once; `None` when they keep nothing.
    pub kept_files: Option<CollectionFiles>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TagViewModel {
    pub description: Option<String>,
    /// Every tag has an image; it is `None` while the file is not on this
    /// device yet.
    pub artwork: Option<Artwork>,
    pub id: TagId,
    pub name: String,
    /// The audio files of the tracks carrying it.
    pub files: CollectionFiles,
}

/// General, user-facing status. `last_error` is where failures of commands,
/// playback, imports and catalog work are reported.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct StatusViewModel {
    pub notification_permission: crate::NotificationPermission,
    pub notification_permission_pending: bool,
    pub last_error: Option<crate::AppError>,
    /// The latest error or warning, to show once and let go (the desktop's
    /// toast): each has a new `id`, even with the same text.
    pub notice: Option<Notice>,
    pub share: Option<crate::ShareView>,
    /// Whether this device can import (ADR 0006).
    pub can_import: bool,
    /// The import running, or the last one.
    pub import: Option<ImportProgressViewModel>,
    /// The loudness of the tracks of this device is being measured (ADR 0007;
    /// desktop only).
    pub measuring: Option<MeasuringProgress>,
}

/// An error or a warning published for the user ([`StatusViewModel::notice`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notice {
    pub id: u64,
    pub text: String,
    /// Something went through, with a caveat; else an error.
    pub warning: bool,
}

/// An import: "312 of 4,000 files". It runs in the background; nothing
/// waits for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportProgressViewModel {
    pub paths: Vec<PathBuf>,
    pub phase: ImportProgressPhase,
    /// Files to process; `None` while they are looked for.
    pub total: Option<usize>,
    /// Files dealt with so far, whatever came of them.
    pub done: usize,
    /// New tracks written to the library.
    pub imported: usize,
    /// Tag images restored to the library.
    pub tag_images_imported: usize,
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
    pub library_id: LibraryId,
    pub library_name: String,
    pub database_path: PathBuf,
    pub files_path: PathBuf,
    /// The members of the library, by name.
    pub devices: Vec<DeviceViewModel>,
    /// The pairing code to show while an invitation is open (`XXXX-XXXX-XXXX`).
    pub invitation_code: Option<String>,
    /// The latest news about devices ("Phone joined the library").
    pub devices_message: Option<String>,
    /// Whether a sync round is currently running.
    pub syncing: bool,
}

/// The device's downloads, for the top bar and its overview: audio files
/// left and done since the queue was last empty, the running ones, and this
/// session's failures; covers are only counted, left and done. Published a few
/// times a second at most.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DownloadsViewModel {
    /// Files remain (audio or covers), or failures the user has not
    /// dismissed (`ClearDownloadFailures`): the top bar shows the downloads.
    pub active: bool,
    pub remaining: usize,
    pub remaining_bytes: u64,
    pub done: usize,
    pub done_bytes: u64,
    /// Covers queued or running, and done since none remained. Their
    /// failures are not shown: they are asked for again after each sync.
    pub covers_remaining: usize,
    pub covers_done: usize,
    /// Rolling transfer rate across active audio downloads, in bytes per second.
    pub bytes_per_second: Option<u64>,
    pub running: Vec<RunningFile>,
    /// The audio files downloaded last (`DownloadState::finished`): their
    /// rows may still say they are being downloaded.
    pub finished: Vec<BlobId>,
    /// The latest failures, the most recent last.
    pub failures: Vec<FailedFile>,
    /// Why nothing is downloaded any more (a full disk); downloading again
    /// resumes.
    pub paused: Option<String>,
    /// About the last request ("Nothing to download"), or the last removal.
    pub message: Option<String>,
    /// The scope whose files are being deleted (`DeleteFiles`), until it ends.
    pub removing: Option<crate::DownloadScope>,
    /// "Cancel all" left automatic downloads on: they queue their tracks
    /// again after the next sync. Cleared by a download asked for, or new
    /// automatic choices.
    pub warning: Option<String>,
    /// Set when the automatic downloads stopped for want of space (the free
    /// space would fall under the margin of the device's settings): the bytes of
    /// the files they still want. Cleared by a run that fits them all.
    pub auto_download_stopped: Option<u64>,
}

/// A measuring pass: tracks measured (or skipped) of those it began with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MeasuringProgress {
    pub done: usize,
    pub total: usize,
}

/// An audio file being downloaded: bytes received of its size.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunningFile {
    pub blob: BlobId,
    pub received: u64,
    pub size: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FailedFile {
    pub blob: BlobId,
    pub reason: String,
}

/// What `Download` of a scope would fetch (`TapeApp::plan_download`): the
/// tracks whose audio file is neither here nor being downloaded.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DownloadPlan {
    pub tracks: u32,
    pub bytes: u64,
    /// The names of the other members that reported having some of those
    /// files, sorted: where they can come from.
    pub sources: Vec<String>,
    /// The space left where files go, if it can be read. A download that
    /// does not fit is refused.
    pub free_bytes: Option<u64>,
}

/// The catalog's estimate for confirming `DeleteFiles`
/// (`TapeApp::plan_removal`). Deletion also checks other libraries and paths.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RemovalPlan {
    /// All the tracks of the scope, whether their file is here or not: what
    /// `DeleteTracks` deletes.
    pub scope_tracks: u32,
    /// Tracks in scope whose audio file is on this device (removable or kept).
    pub local_tracks: u32,
    /// Tracks in scope whose files would be removed.
    pub tracks: u32,
    /// Total size of the distinct files that would be removed.
    pub bytes: u64,
    /// Removed tracks whose audio no other member reported having.
    pub last_copies: u32,
    /// Local tracks in scope whose audio is kept by automatic downloads.
    pub auto_kept: u32,
    /// The track playing, if its file is kept in this scope.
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
    pub platform: Option<tape_core::ops::DevicePlatform>,
    /// Its device id in this library (to remove it).
    pub id: String,
    /// The device on the network: what syncing is reported by.
    pub peer: String,
    pub name: String,
    pub this_device: bool,
    /// Syncing with it; nothing for this device.
    pub sync: DeviceSyncViewModel,
}

/// How joining a library stands in onboarding. Joining pairs with the inviter
/// and syncs with it before opening the library.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum JoiningViewModel {
    /// Setup is ready for a command.
    #[default]
    Idle,
    Pairing,
    /// Operations received so far in the running attempt, and how many it
    /// has to receive (0 until known).
    Syncing {
        received: u64,
        to_receive: u64,
    },
    /// The first sync is done: the library opens once the user has finished
    /// the onboarding screens.
    Synced,
    /// The library is being opened.
    Opening,
}

/// Where syncing with another device stands (nothing meaningful for
/// `this_device`). Updated page by page while a sync runs; both come from
/// `devices::sync::status`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DeviceSyncViewModel {
    pub state: SyncState,
    pub reachability: Reachability,
    /// When the last successful sync with it ended, whatever the state:
    /// the order of the devices list.
    pub last_synced_at_ms: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SyncState {
    /// A sync with it is running, in either direction.
    Syncing,
    /// The first sync with it is running (it was just paired): how far
    /// along, 0 to 100.
    Pairing { percent: u8 },
    /// When the last successful sync with it ended, in ms since the Unix
    /// epoch; `None` if it never did.
    LastSynced(Option<u64>),
    /// It answered, but the last sync failed: why, for the user.
    Error(String),
}

impl Default for SyncState {
    fn default() -> Self {
        Self::LastSynced(None)
    }
}

/// Whether a device answers on the network: the dot beside it, and whether
/// files can be downloaded from it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Reachability {
    /// Heard from in the last two minutes, and not failed to answer since;
    /// the last sync did not fail.
    Reachable,
    /// Not heard from in the last two minutes, or failed to answer since.
    #[default]
    Unreachable,
    /// It answered, but the last sync failed ([`SyncState::Error`]).
    Failing,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn artwork(edges: &[u32], original: Option<&str>) -> Artwork {
        Artwork {
            thumbnails: edges
                .iter()
                .map(|&edge| (edge, PathBuf::from(format!("{edge}.jpg"))))
                .collect(),
            original: original.map(PathBuf::from),
            size: ImageSize {
                width: 1000,
                height: 1000,
            },
        }
    }

    #[test]
    fn artwork_path_is_the_smallest_file_that_is_big_enough() {
        let art = artwork(&[64, 256, 1024], Some("original.png"));
        assert_eq!(art.path(64), Some(Path::new("64.jpg")));
        assert_eq!(art.path(65), Some(Path::new("256.jpg")));
        assert_eq!(art.path(1024), Some(Path::new("1024.jpg")));
        assert_eq!(art.path(1025), Some(Path::new("original.png")));
        assert_eq!(
            artwork(&[64, 256], None).path(1000),
            Some(Path::new("256.jpg"))
        );
        assert_eq!(artwork(&[], None).path(64), None);
        assert_eq!(
            artwork(&[], Some("original.png")).path(64),
            Some(Path::new("original.png"))
        );
    }
}

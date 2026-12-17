use serde::{Deserialize, Serialize};

use std::ops::Range;
use std::path::PathBuf;

use tape_core::{
    AlbumId, AlbumSortOrder, ArtistId, BlobId, Placement, TagId, TrackId, TrackSortOrder,
};

/// An album or artist detail, shown as a page or beside the listing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Page {
    Album(AlbumId),
    Artist(ArtistId),
}

/// Which image slot on an artist is being updated.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArtistImageSlot {
    /// Default photo shown in lists, search, and as fallback in the artist view.
    Default,
    /// Optional larger header photo for the artist view.
    Banner,
}

/// What a frontend asks of the app, grouped by who handles it.
#[derive(Debug)]
pub enum AppCommand {
    SelectPlayer(Option<String>),
    PlayerPicker(bool),
    SetRemoteVolume {
        device: String,
        session: String,
        output: String,
        percent: u8,
    },
    QuickPlayback {
        device: String,
        play: bool,
    },
    LocalPlayback(PlaybackCommand),
    Playback(PlaybackCommand),
    Catalog(CatalogCommand),
    Files(FileCommand),
    Imports(ImportCommand),
    Tags(TagCommand),
    SetArtistImage {
        artist: ArtistId,
        slot: ArtistImageSlot,
        image: Option<PathBuf>,
    },
    Devices(DeviceCommand),
    Notifications(NotificationCommand),
    UpdateDeviceSettings(crate::DeviceSettingsChange),
    /// This device leaves the library: it writes its own `RemoveDevice`,
    /// tries to hand it (and what is pending) to reachable members for a few
    /// seconds, forgets the library and goes back to onboarding, then deletes the
    /// library's database and the files no recorded library uses. The
    /// user's own files are never touched.
    LeaveLibrary,
}

#[derive(Debug)]
pub enum NotificationCommand {
    RequestNotificationPermission,
    RefreshNotificationPermission,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum RequestType {
    Home,
    FullLibrary(GroupBy),
    TagView(TagSelection),
}

impl Default for RequestType {
    fn default() -> Self {
        Self::FullLibrary(GroupBy::default())
    }
}

impl RequestType {
    pub fn selected_tags(&self) -> Option<&[TagId]> {
        match self {
            Self::Home | Self::FullLibrary(_) => None,
            Self::TagView(selection) => Some(selection.ids()),
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum GroupBy {
    Artist,
    #[default]
    Album,
    Track,
}

/// A canonical set of tags. An empty set selects untagged tracks.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(from = "Vec<TagId>")]
pub struct TagSelection(Vec<TagId>);

impl TagSelection {
    pub fn new(mut tags: Vec<TagId>) -> Self {
        tags.sort();
        tags.dedup();
        Self(tags)
    }

    pub fn ids(&self) -> &[TagId] {
        &self.0
    }
}

impl From<Vec<TagId>> for TagSelection {
    fn from(ids: Vec<TagId>) -> Self {
        Self::new(ids)
    }
}

#[derive(Debug)]
pub enum CatalogCommand {
    /// Preview reported file availability without selecting a player.
    ViewAvailability(Option<tape_core::ops::DeviceId>),
    /// Read whole-library statistics once, independently of the listing.
    ShowListeningStats {
        period: crate::StatsPeriod,
        back: u32,
    },
    /// Pick a new duel and read the Elo ranking, once.
    ShowRanking,
    /// The user decided the duel shown between `left` and `right`, then a
    /// new one is shown. Ignored unless that duel is still the one shown.
    DecideDuel {
        left: TrackId,
        right: TrackId,
        outcome: crate::DuelOutcome,
    },
    /// Play this track of the duel shown from `at` (ms), or without `at`
    /// from where it was left, or pause it if it plays: the other one pauses
    /// where it is. Not the main player's.
    PreviewDuelTrack {
        track: TrackId,
        at: Option<u64>,
    },
    /// Stop listening to the duel's tracks: the user left the duel.
    StopDuelPreview,
    // search
    /// Search the library for this text: the answer is published on the
    /// search palette node, with the text it answers. It changes no listing.
    SearchPalette(String),
    /// Record an artist, album or track clicked from search on this device.
    RecordSearchHistory(tape_catalog::SearchItem),
    /// Forget this device's recent search history.
    ClearSearchHistory,

    /// Show a catalog listing (with the current `local_only` filter and its
    /// remembered sort): the desktop's rail. The stacks are left as they are.
    Show(RequestType),
    /// Toggle the "only on this device" filter on the current listing.
    SetLocalOnly(bool),
    /// Open a page on `stack`, unless it is the page on top: then that entry
    /// takes the new track and keeps its title (ADR 0016). Dropped unless
    /// `version` is the stack's (`Navigation::version`).
    Push {
        version: crate::NavigationVersion,
        stack: crate::StackId,
        route: crate::Route,
        title: String,
        track: Option<TrackId>,
    },
    /// Remove `entry` and the entries over it. Nothing if `entry` is not in
    /// `stack`.
    Close {
        stack: crate::StackId,
        entry: crate::EntryId,
    },
    /// Empty `stack`.
    CloseAll(crate::StackId),
    /// Show `stack`, as it was left.
    ShowStack(crate::StackId),
    /// Other rows of the listing at `version`, at most `MAX_ROWS` of them.
    /// Dropped unless `version` matches the active catalog state.
    SetRange {
        version: crate::CatalogVersion,
        range: Range<usize>,
    },
    /// Sort the tracks of the listing at `version` by this key first, in this
    /// order; the two keys before it, without this one, break ties. Remembered
    /// for this view on this device; the listing restarts at the first row.
    /// Dropped unless `version` matches the active catalog state;
    /// `TagOrder` (always ascending) also requires exactly one tag selected.
    SortTracks {
        version: crate::CatalogVersion,
        first: TrackSortOrder,
    },
    /// Sort the albums of the listing at `version` by this key first, as
    /// `SortTracks`. Dropped unless `version` matches the active catalog state.
    SortAlbums {
        version: crate::CatalogVersion,
        first: AlbumSortOrder,
    },
    /// Delete the tracks of this scope from the library, for every device:
    /// `DeleteTrack` operations, irreversible. Their downloads stop and
    /// their audio files are deleted from this device, the playing track's
    /// too, except those the user's own folders hold and those another
    /// track or library on the device uses (`plan_removal` counts them).
    /// Covers stay in the device storage.
    DeleteTracks(DownloadScope),
    RefreshLibrary,
}

#[derive(Debug)]
pub enum ImportCommand {
    /// Import one or more folders or files, after the imports already asked for.
    ImportPaths(Vec<PathBuf>),
    /// Stop the import running and drop those waiting.
    CancelImports,
}

/// What to export from the open library.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExportScope {
    /// The whole library: all tracks and every tag playlist + image.
    Library,
    /// Specific tracks (exported flat as audio files).
    Tracks(Vec<TrackId>),
    /// Specific albums (each in its own album folder).
    Albums(Vec<AlbumId>),
    /// Specific artists (artist/album folders).
    Artists(Vec<ArtistId>),
    /// A single tag: its tracks, `.m3u8` playlist, and tag image in one folder.
    Tag(TagId),
}

/// How to traverse the current view's complete, ordered list of local tracks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Order {
    Canonic,
    Random,
    /// Start at this track, then continue in the view's order, without shuffle.
    StartingAt(TrackId),
}

/// What may be added explicitly, independently of the current view.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum QueueSource {
    Track(TrackId),
    /// These albums' tracks, album after album in this order.
    Albums(Vec<AlbumId>),
    /// These artists' tracks, artist after artist in this order.
    Artists(Vec<ArtistId>),
    Tag(TagId),
}

#[derive(Debug, Serialize, Deserialize)]
pub enum PlaybackCommand {
    /// Play the catalog view at `version`. The app verifies `version` and
    /// captures its source before queueing work; stale commands are dropped.
    Play {
        version: crate::CatalogVersion,
        order: Order,
    },
    /// Play this album or artist independently of the current catalog view.
    PlayCollection(Page, Order),
    /// Play this tag in its track order or shuffled, independently of the current catalog view.
    PlayTag(TagId, Order),
    /// Insert the source, in order, before the tracks already queued.
    PlayNext(QueueSource),
    /// Insert a track on the tape immediately after the head and play it.
    PlayTrackNow(TrackId),
    /// Append the source, in order, after the tracks already queued.
    AddToQueue(QueueSource),
    /// Answer the replacement prompt identified by this request.
    ConfirmTracklistReplacement {
        request_id: u64,
        replace: bool,
    },
    /// Read a bounded tracklist page; `None` follows the head.
    ReadTracklistPage {
        start: Option<usize>,
    },
    Resume,
    Pause,
    Stop,
    TogglePlayback,
    /// Seek within the currently loaded track occurrence.
    Seek {
        version: crate::PlayerVersion,
        position_ms: u64,
    },
    Previous,
    Skip,
    /// Set the tracklist repeat mode (`Off`, `All`, `One`).
    SetRepeat(crate::Repeat),

    // tracklist
    /// Play the track at this position of the tracklist without changing the
    /// order of the tracklist.
    ActivateTracklistEntry {
        version: crate::TracklistVersion,
        position: usize,
        play: bool,
    },
    /// Move a non-current entry of the tracklist so that it ends at `to`
    /// (counted after the move), in the Queue when `queued`: into History
    /// before the current entry, or after it into the Queue or Next up.
    MoveTracklistEntry {
        version: crate::TracklistVersion,
        from: usize,
        to: usize,
        queued: bool,
    },
    /// Remove a non-current entry at this position of the tracklist.
    RemoveTracklistEntry {
        version: crate::TracklistVersion,
        position: usize,
    },
    /// Clear all upcoming entries without stopping the current track.
    ClearTracklist,
    /// Remove all upcoming manually queued entries without stopping the current track.
    ClearQueue,
}

/// What a new tag starts with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NewTagContent {
    Track(TrackId),
    /// The tracks of the album, in its order (disc, track number).
    Album(AlbumId),
}

#[derive(Debug)]
pub enum TagCommand {
    SetDescription {
        tag_id: TagId,
        description: Option<String>,
    },
    /// `Some(path)` sets the user's picture; `None` sets a new generated
    /// one. A tag always has an image, so there is no way to clear it.
    SetImage {
        tag_id: TagId,
        image: Option<std::path::PathBuf>,
    },
    /// Read the tags of this track and publish them on the track tags node;
    /// a change to them is published again while it is the track there.
    LoadTrackTags(TrackId),
    ToggleTrackTag {
        track_id: TrackId,
        tag_id: TagId,
    },
    /// Create a tag, and in the same step put `with` in it.
    CreateTag {
        name: String,
        with: Option<NewTagContent>,
    },
    RenameTag {
        tag_id: TagId,
        name: String,
    },
    DeleteTag {
        tag_id: TagId,
    },
    AddTracksToTag {
        tag_id: TagId,
        track_ids: Vec<TrackId>,
    },
    /// Take these tracks out of the tag; they stay in the library.
    RemoveTracksFromTag {
        tag_id: TagId,
        track_ids: Vec<TrackId>,
    },
    /// Add the tracks of these albums, each in its order (disc, track number).
    AddAlbumsToTag {
        tag_id: TagId,
        album_ids: Vec<AlbumId>,
    },
    /// Add the tracks of these artists, each in its page's order.
    AddArtistsToTag {
        tag_id: TagId,
        artist_ids: Vec<ArtistId>,
    },
    /// Move these tracks of the tag, in this order, to the gap `placement`
    /// names: just before or after a track of the tag that is not moved.
    MoveTracks {
        tag_id: TagId,
        track_ids: Vec<TrackId>,
        placement: Placement,
    },
}

#[derive(Debug)]
pub enum DeviceCommand {
    /// Re-read the local system name and update this library membership.
    RefreshDeviceName,
    /// Trigger an immediate sync round with the other devices in this library.
    SyncNow,
    /// Show a pairing code to add a device to this library.
    InviteDevice,
    CancelInvitation,
    /// The device may no longer sync this library (a lost phone).
    RemoveDevice {
        device_id: String,
    },
}

#[derive(Debug)]
pub enum FileCommand {
    /// Download from other devices the files of these tracks that this
    /// device does not have (audio and covers). Refused when they do not
    /// fit in the free space. A file that went missing is skipped, except
    /// for one track asked for alone: it is downloaded again.
    Download(DownloadScope),
    /// Stop downloading the files of these tracks; what was started is
    /// deleted.
    CancelDownloads(DownloadScope),
    /// Stop every download queued or running. Automatic downloads and
    /// covers are asked for again after the next sync.
    CancelAllDownloads,
    /// The user saw the downloads' failures: forget them.
    ClearDownloadFailures,
    /// Delete from this device the audio files of these tracks, to free
    /// space or download them again: the tracks, covers and the user's own
    /// files stay, even a file no other device has (`plan_removal` counts
    /// them, to warn first). Cancels the scope's downloads first. Keeps, and counts, the
    /// file of the track playing, those another library on the device uses,
    /// and those outside the app's folders; for one track, keeping it is
    /// refused with the reason.
    DeleteFiles(DownloadScope),
    /// Choose whether to keep every track of the open library carrying this tag.
    /// The audio of kept tracks is
    /// downloaded by itself, those tagged later on other devices included, while
    /// the free space stays above `DeviceSettings::auto_download_margin_bytes`
    /// (ADR 0005, "Automatic downloads"). It only adds files: untagging
    /// or choosing fewer tags deletes nothing.
    SetAutoDownloadTag { tag: TagId, keep: bool },
    /// Keep the whole open library on this device, with the same margin as tags.
    SetAutoDownloadLibrary { keep: bool },
}

/// Which tracks a download or a removal is about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DownloadScope {
    Track(TrackId),
    /// A selection of tracks.
    Tracks(Vec<TrackId>),
    /// The tracks whose audio files these are: downloads shown failed. A
    /// cover's file is no track's audio: nothing.
    Files(Vec<BlobId>),
    Albums(Vec<AlbumId>),
    Artists(Vec<ArtistId>),
    /// The tracks that have all these tags, as in the catalog.
    Tags(Vec<TagId>),
    /// The whole library.
    Library,
}

#[derive(Debug)]
pub enum OnboardingCommand {
    UpdateDeviceSettings(crate::DeviceSettingsChange),
    CreateLibrary {
        name: String,
    },
    /// Join a library shown on another device, with its pairing code. The
    /// device pairs, then syncs with it for the first time while onboarding
    /// goes on ([`crate::JoiningViewModel`]).
    JoinLibrary {
        code: String,
    },
    /// The user is done with the onboarding screens. The joined library
    /// opens as soon as its first sync is done (at once if it already is).
    /// Ignored when no library is being joined.
    Finish,
}

#[derive(Debug)]
pub(crate) enum RuntimeCommand {
    App(AppCommand),
    Onboarding(OnboardingCommand),
}

/// A command tagged with the session generation it was dispatched for.
#[derive(Debug)]
pub(crate) struct SessionCommand {
    pub(crate) generation: u64,
    pub(crate) command: RuntimeCommand,
}

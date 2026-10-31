use std::collections::HashSet;
use std::ops::Range;
use std::path::PathBuf;

use tape_core::tracklist::TrackListPosition;
use tape_core::{AlbumId, ArtistId, TagId, TrackId};

use crate::CatalogGroupSort;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CatalogFilter {
    Tags(Option<HashSet<TagId>>),
    Album(AlbumId),
    Artist(ArtistId),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CatalogQuery {
    pub group_and_sort_by: CatalogGroupSort,
    pub filter: CatalogFilter,
    pub requested_range: Range<usize>,
}

#[derive(Debug)]
pub enum AppCommand {
    // search
    SetSearchQuery(String),

    // catalog
    SetCatalogQuery(CatalogQuery),
    ImportPath(PathBuf),

    // music control
    PlayTrack(TrackId),
    TogglePlayback,
    Seek(u64),
    Previous,
    Skip,
    RefreshPlayback,

    // tracklist
    ActivateTracklistEntry(TrackListPosition),
    ClearTracklist,
    RestartCurrentTrack,

    // network
    RefreshLibrary,
    StartPairingServer,
    CancelPairingServer,
    SyncLibrary,
    DownloadTrack {
        track_id: TrackId,
    },
    DownloadTracks {
        track_ids: Vec<TrackId>,
    },
    RefreshAllPeerStatuses,

    // tags
    ToggleTrackTag {
        track_id: TrackId,
        tag_id: TagId,
    },
    CreateTag {
        name: String,
        track_id: Option<TrackId>,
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
    SetTagFilter {
        tag_ids: Option<Vec<TagId>>,
    },
}

#[derive(Debug)]
pub enum SetupCommand {
    CreateLibrary { name: String },
    StartLibraryDiscovery,
    StopLibraryDiscovery,
    SubmitPairingCode { peer_id: String, code: String },
}

#[derive(Debug)]
pub(crate) enum RuntimeCommand {
    App(AppCommand),
    Setup(SetupCommand),
}

/// A command tagged with the session generation it was dispatched for.
#[derive(Debug)]
pub(crate) struct SessionCommand {
    pub(crate) generation: u64,
    pub(crate) command: RuntimeCommand,
}

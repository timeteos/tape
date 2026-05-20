use std::collections::HashSet;
use std::path::PathBuf;

use tape_core::tracklist::TrackListPosition;
use tape_core::{AlbumId, ArtistId, TagId, TrackId};

use crate::{AlbumSortAttribute, LibraryGroupBy, TrackSortAttribute};

#[derive(Debug)]
pub enum AppCommand {
    SetSearchQuery(String),
    SetGroupBy(LibraryGroupBy),
    SetLibraryTrackVisibleRange {
        start: usize,
        end: usize,
    },
    ToggleSort(TrackSortAttribute),
    ToggleAlbumSort(AlbumSortAttribute),
    ViewAlbum(AlbumId),
    BackFromAlbum,
    ViewArtist(ArtistId),
    BackFromArtist,
    SelectTrack(TrackId),
    ActivateTrackFromView {
        track_id: TrackId,
        shuffling: bool,
    },
    ActivateTracklistEntry(TrackListPosition),
    PlayTrack(TrackId),
    TogglePlayback,
    SnapTracklistToCurrent,
    ClearTracklist,
    Previous,
    Seek(u64),
    Skip,
    RestartCurrentTrack,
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
    ToggleTrackTag {
        track_id: TrackId,
        tag_id: TagId,
    },
    CreateTag {
        name: String,
        track_id: Option<TrackId>,
    },
    SetSelectedTags(Option<HashSet<TagId>>),
    RefreshAllPeerStatuses,
}

#[derive(Debug)]
pub enum SetupCommand {
    ImportPath(PathBuf),
    StartLibraryDiscovery,
    StopLibraryDiscovery,
    SubmitPairingCode(String),
}

#[derive(Debug)]
#[allow(dead_code)]
pub(crate) enum RuntimeCommand {
    App(AppCommand),
    Setup(SetupCommand),
}

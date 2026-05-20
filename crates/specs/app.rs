#[derive(Clone)]
pub struct AppView {
    pub root: ViewNode<AppViewModel>,
    pub player: ViewNode<Option<PlayerViewModel>>,
    pub library: ViewNode<LibraryViewModel>,
    pub tracklist: ViewNode<TracklistViewModel>,
    pub search: ViewNode<SearchBarViewModel>,
    pub tags: ViewNode<TagsViewModel>,
    pub status: ViewNode<StatusViewModel>,
    pub replication: ViewNode<ReplicationViewModel>,
    pub library_info: ViewNode<LibraryInfoViewModel>,
}

#[derive(Clone)]
pub struct AppState {
    library: Library,
    pub root: RuntimeNode<AppViewModel>,
    pub player: RuntimeNode<Option<PlayerViewModel>>,
    pub library: RuntimeNode<LibraryViewModel>,
    pub tracklist: RuntimeNode<TracklistViewModel>,
    pub search: RuntimeNode<SearchBarViewModel>,
    pub tags: RuntimeNode<TagsViewModel>,
    pub status: RuntimeNode<StatusViewModel>,
    pub replication: RuntimeNode<ReplicationViewModel>,
    pub library_info: RuntimeNode<LibraryInfoViewModel>,
}

impl AppState {
    fn to_view(&self) -> AppView {
        AppView {
            self.root.view_node(),
            ...
        }
    }

    fn to_command_view(&self) -> CommandView<AppCommand, AppView> {
        CommandView {
            commands: CommandSender<AppCommand>::new(),
            views: self.to_view()
        }
    }
}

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

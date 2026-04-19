use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::fs;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use lofty::picture::PictureType;
use lofty::prelude::TaggedFileExt;
use lofty::read_from_path;
use tape_catalog::{CatalogEngine, CatalogError};
use tape_core::tracklist::{
    At as TracklistAt, ShuffledGenerator, SliceGenerator, TrackList, TrackListGenerator,
    TrackListPosition,
};
use tape_core::{AlbumId, BlobId, DeviceId, Track, TrackId, TrackSource};
use tape_playback::{
    PlaybackError, PlaybackEvent, PlaybackService, PlaybackSnapshot, PlaybackStatus,
};
use tape_store::{BlobCacheStatus, BlobStore, LibsqlStore, LibsqlStoreConfig, StoreError};
use tokio::runtime::{Builder, Runtime};
use tokio::sync::{broadcast, mpsc, watch};
use tokio::time::MissedTickBehavior;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppShellConfig {
    pub device_id: DeviceId,
    pub db_path: PathBuf,
}

impl AppShellConfig {
    pub fn new(device_id: impl Into<DeviceId>, db_path: impl Into<PathBuf>) -> Self {
        Self {
            device_id: device_id.into(),
            db_path: db_path.into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppError {
    pub message: String,
}

impl AppError {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

impl fmt::Display for AppError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for AppError {}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LibraryGroupBy {
    #[default]
    Track,
    Album,
    Artist,
}

impl LibraryGroupBy {
    pub fn label(self) -> &'static str {
        match self {
            Self::Track => "Track",
            Self::Album => "Album",
            Self::Artist => "Artist",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LibraryViewQuery {
    pub search_query: String,
    pub group_by: LibraryGroupBy,
    pub sort_attribute: TrackSortAttribute,
    pub sort_ascending: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TrackSortAttribute {
    Title,
    Album,
    #[default]
    Artist,
    Duration,
}

impl TrackSortAttribute {
    pub fn label(self) -> &'static str {
        match self {
            Self::Title => "Title",
            Self::Album => "Album",
            Self::Artist => "Artist",
            Self::Duration => "Duration",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AlbumSortAttribute {
    Name,
    #[default]
    Artist,
}

impl AlbumSortAttribute {
    pub fn label(self) -> &'static str {
        match self {
            Self::Name => "Name",
            Self::Artist => "Artist",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrackAvailability {
    ReadyLocal,
    Downloading,
    RemoteOnly,
    Missing,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrackRowViewModel {
    pub id: TrackId,
    pub title: String,
    pub album: String,
    pub artist: String,
    pub duration_label: String,
    pub disc_number: Option<u32>,
    pub track_number: Option<u32>,
    pub availability: TrackAvailability,
    pub is_selected: bool,
    pub is_current: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AlbumViewModel {
    pub album_id: Option<AlbumId>,
    pub album_title: String,
    pub artist_name: String,
    pub artwork_path: Option<PathBuf>,
    pub track_count: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArtistViewModel {
    pub artist_id: tape_core::ArtistId,
    pub artist_name: String,
    pub album_count: usize,
    pub track_count: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Group {
    Track { selected: bool },
    Album { selected: bool },
    Artist { selected: bool },
}

impl Group {
    pub fn selected(self) -> bool {
        match self {
            Self::Track { selected } | Self::Album { selected } | Self::Artist { selected } => {
                selected
            }
        }
    }

    pub fn kind(self) -> LibraryGroupBy {
        match self {
            Self::Track { .. } => LibraryGroupBy::Track,
            Self::Album { .. } => LibraryGroupBy::Album,
            Self::Artist { .. } => LibraryGroupBy::Artist,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LibraryHeaderViewModel {
    pub groups: [Group; 3],
}

impl Default for LibraryHeaderViewModel {
    fn default() -> Self {
        Self {
            groups: [
                Group::Track { selected: true },
                Group::Album { selected: false },
                Group::Artist { selected: false },
            ],
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TrackData {
    pub total_count: usize,
    pub visible_range: Range<usize>,
    pub rows: Vec<TrackRowViewModel>,
    pub sort_attribute: TrackSortAttribute,
    pub sort_ascending: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct AlbumData {
    pub total_count: usize,
    pub visible_range: Range<usize>,
    pub rows: Vec<AlbumViewModel>,
    pub sort_attribute: AlbumSortAttribute,
    pub sort_ascending: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct AlbumDetailViewModel {
    pub album_index: usize,
    pub album: Option<AlbumViewModel>,
    pub tracks: Vec<TrackRowViewModel>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ArtistData {
    pub total_count: usize,
    pub visible_range: Range<usize>,
    pub rows: Vec<ArtistViewModel>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LibraryData {
    Track(TrackData),
    Album(AlbumData),
    AlbumDetail(AlbumDetailViewModel),
    Artist(ArtistData),
}

impl Default for LibraryData {
    fn default() -> Self {
        Self::Track(TrackData::default())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LibraryViewModel {
    pub header: LibraryHeaderViewModel,
    pub selected_track_id: Option<TrackId>,
    pub data: LibraryData,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TracklistEntryKind {
    Current,
    History,
    Manual,
    Generated,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TracklistEntryViewModel {
    pub id: TrackId,
    pub title: String,
    pub artist: String,
    pub kind: TracklistEntryKind,
    pub position: Option<TrackListPosition>,
}

impl TracklistEntryViewModel {
    pub fn is_current(&self) -> bool {
        self.kind == TracklistEntryKind::Current
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TracklistViewModel {
    pub total_count: usize,
    pub visible_range: Range<usize>,
    pub rows: Vec<TracklistEntryViewModel>,
}

const TRACKLIST_PREVIEW_LEN: usize = 64;
const PREVIOUS_TRACK_THRESHOLD_MS: u64 = 2_000;

#[derive(Debug, Copy, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
struct TrackKey(usize);

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PlayerViewModel {
    pub track_id: Option<TrackId>,
    pub title: String,
    pub artist: String,
    pub status: PlaybackStatus,
    pub position_ms: u64,
    pub duration_ms: Option<u64>,
    pub artwork_path: Option<PathBuf>,
}

impl PlayerViewModel {
    pub fn has_track(&self) -> bool {
        self.track_id.is_some()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SearchBarViewModel {
    pub query: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TagsViewModel {}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct StatusViewModel {
    pub last_error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct AppViewModel {
    pub player: Option<PlayerViewModel>,
    pub library: LibraryViewModel,
    pub tracklist: TracklistViewModel,
    pub search: SearchBarViewModel,
    pub tags: TagsViewModel,
    pub status: StatusViewModel,
}

#[derive(Clone)]
pub struct AppShell {
    inner: Arc<AppShellInner>,
}

struct AppShellInner {
    config: AppShellConfig,
    _runtime: Runtime,
    commands: mpsc::UnboundedSender<AppCommand>,
    player_view: watch::Receiver<Option<PlayerViewModel>>,
    library_view: watch::Receiver<LibraryViewModel>,
    tracklist_view: watch::Receiver<TracklistViewModel>,
    search_view: watch::Receiver<SearchBarViewModel>,
    tags_view: watch::Receiver<TagsViewModel>,
    status_view: watch::Receiver<StatusViewModel>,
}

#[derive(Debug)]
enum AppCommand {
    SetSearchQuery(String),
    SetGroupBy(LibraryGroupBy),
    ToggleSort(TrackSortAttribute),
    ToggleAlbumSort(AlbumSortAttribute),
    ViewAlbum(usize),
    BackFromAlbum,
    SelectTrack(TrackId),
    ActivateTrackFromView { track_id: TrackId, shuffling: bool },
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
}

#[derive(Debug, Default)]
struct ProjectionState {
    library_query: LibraryViewQuery,
    selected_track_id: Option<TrackId>,
    library_rows: Vec<TrackRowViewModel>,
    album_rows: Vec<AlbumViewModel>,
    artist_rows: Vec<ArtistViewModel>,
    album_sort_attribute: AlbumSortAttribute,
    album_sort_ascending: bool,
    selected_album_index: Option<usize>,
    track_catalog: Vec<TrackMetadata>,
    track_keys_by_id: BTreeMap<TrackId, TrackKey>,
    tracklist: Option<AppTrackList>,
    tracklist_preview_start: usize,
    tracklist_preview: Vec<TracklistEntryViewModel>,
    playback_snapshot: PlaybackSnapshot,
    artwork_path: Option<PathBuf>,
    last_error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct TrackMetadata {
    id: TrackId,
    title: String,
    artist: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum TracklistGroupScope {
    WholeView,
    Album {
        album_id: Option<tape_core::AlbumId>,
        album_title: Option<String>,
    },
    Artist {
        artist_id: tape_core::ArtistId,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum AppTrackListGenerator {
    Sequential(SliceGenerator<TrackKey>),
    Shuffled(ShuffledGenerator<TrackKey>),
}

type AppTrackList = TrackList<TrackKey, AppTrackListGenerator>;

struct AppController {
    catalog: Arc<CatalogEngine<LibsqlStore>>,
    playback: Arc<PlaybackService<CatalogEngine<LibsqlStore>>>,
    playback_events: broadcast::Receiver<PlaybackEvent>,
    commands: mpsc::UnboundedReceiver<AppCommand>,
    player_view: watch::Sender<Option<PlayerViewModel>>,
    library_view: watch::Sender<LibraryViewModel>,
    tracklist_view: watch::Sender<TracklistViewModel>,
    search_view: watch::Sender<SearchBarViewModel>,
    tags_view: watch::Sender<TagsViewModel>,
    status_view: watch::Sender<StatusViewModel>,
    artwork_cache_dir: PathBuf,
    state: ProjectionState,
    last_player_view: Option<PlayerViewModel>,
    last_library_view: LibraryViewModel,
    last_tracklist_view: TracklistViewModel,
    last_search_view: SearchBarViewModel,
    last_tags_view: TagsViewModel,
    last_status_view: StatusViewModel,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
struct DirtyViews {
    player: bool,
    library: bool,
    tracklist: bool,
    search: bool,
    tags: bool,
    status: bool,
}

impl DirtyViews {
    fn all() -> Self {
        Self {
            player: true,
            library: true,
            tracklist: true,
            search: true,
            tags: true,
            status: true,
        }
    }

    fn player() -> Self {
        Self {
            player: true,
            ..Self::default()
        }
    }

    fn library() -> Self {
        Self {
            library: true,
            ..Self::default()
        }
    }

    fn tracklist() -> Self {
        Self {
            tracklist: true,
            ..Self::default()
        }
    }

    fn status() -> Self {
        Self {
            status: true,
            ..Self::default()
        }
    }

    fn with_library(mut self) -> Self {
        self.library = true;
        self
    }

    fn with_tracklist(mut self) -> Self {
        self.tracklist = true;
        self
    }

    fn with_search(mut self) -> Self {
        self.search = true;
        self
    }

    fn with_status(mut self) -> Self {
        self.status = true;
        self
    }
}

impl AppShell {
    pub fn open(config: AppShellConfig) -> Result<Self, AppError> {
        let runtime = Builder::new_multi_thread()
            .enable_all()
            .build()
            .map_err(|error| AppError::new(format!("failed to build tokio runtime: {error}")))?;

        let store = runtime.block_on(LibsqlStore::open(LibsqlStoreConfig::Local {
            path: config.db_path.clone(),
        }))?;
        let catalog = Arc::new(CatalogEngine::new(config.device_id.clone(), store));
        let playback = Arc::new(PlaybackService::new(catalog.clone()).map_err(AppError::from)?);
        let playback_events = playback.subscribe_events();

        let (commands, command_rx) = mpsc::unbounded_channel();
        let (player_view_tx, player_view_rx) = watch::channel(None);
        let (library_view_tx, library_view_rx) = watch::channel(LibraryViewModel::default());
        let (tracklist_view_tx, tracklist_view_rx) = watch::channel(TracklistViewModel::default());
        let (search_view_tx, search_view_rx) = watch::channel(SearchBarViewModel::default());
        let (tags_view_tx, tags_view_rx) = watch::channel(TagsViewModel::default());
        let (status_view_tx, status_view_rx) = watch::channel(StatusViewModel::default());

        let controller = runtime.block_on(AppController::bootstrap(
            catalog.clone(),
            playback.clone(),
            playback_events,
            command_rx,
            player_view_tx,
            library_view_tx,
            tracklist_view_tx,
            search_view_tx,
            tags_view_tx,
            status_view_tx,
            artwork_cache_dir_for_db(&config.db_path),
        ))?;

        runtime.spawn(async move {
            controller.run().await;
        });

        Ok(Self {
            inner: Arc::new(AppShellInner {
                config,
                _runtime: runtime,
                commands,
                player_view: player_view_rx,
                library_view: library_view_rx,
                tracklist_view: tracklist_view_rx,
                search_view: search_view_rx,
                tags_view: tags_view_rx,
                status_view: status_view_rx,
            }),
        })
    }

    pub fn summary(&self) -> &'static str {
        "single-process shell embedding UI, player, catalog node and replication"
    }

    pub fn device_id(&self) -> &DeviceId {
        &self.inner.config.device_id
    }

    pub fn db_path(&self) -> &Path {
        &self.inner.config.db_path
    }

    pub fn view(&self) -> AppViewModel {
        AppViewModel {
            player: self.player_view(),
            library: self.library_view(),
            tracklist: self.tracklist_view(),
            search: self.search_view(),
            tags: self.tags_view(),
            status: self.status_view(),
        }
    }

    pub fn player_view(&self) -> Option<PlayerViewModel> {
        self.inner.player_view.borrow().clone()
    }

    pub fn subscribe_player(&self) -> watch::Receiver<Option<PlayerViewModel>> {
        self.inner.player_view.clone()
    }

    pub fn library_view(&self) -> LibraryViewModel {
        self.inner.library_view.borrow().clone()
    }

    pub fn subscribe_library(&self) -> watch::Receiver<LibraryViewModel> {
        self.inner.library_view.clone()
    }

    pub fn tracklist_view(&self) -> TracklistViewModel {
        self.inner.tracklist_view.borrow().clone()
    }

    pub fn subscribe_tracklist(&self) -> watch::Receiver<TracklistViewModel> {
        self.inner.tracklist_view.clone()
    }

    pub fn search_view(&self) -> SearchBarViewModel {
        self.inner.search_view.borrow().clone()
    }

    pub fn subscribe_search(&self) -> watch::Receiver<SearchBarViewModel> {
        self.inner.search_view.clone()
    }

    pub fn tags_view(&self) -> TagsViewModel {
        self.inner.tags_view.borrow().clone()
    }

    pub fn subscribe_tags(&self) -> watch::Receiver<TagsViewModel> {
        self.inner.tags_view.clone()
    }

    pub fn status_view(&self) -> StatusViewModel {
        self.inner.status_view.borrow().clone()
    }

    pub fn subscribe_status(&self) -> watch::Receiver<StatusViewModel> {
        self.inner.status_view.clone()
    }

    pub fn set_search_query(&self, query: impl Into<String>) -> Result<(), AppError> {
        self.send(AppCommand::SetSearchQuery(query.into()))
    }

    pub fn clear_search(&self) -> Result<(), AppError> {
        self.send(AppCommand::SetSearchQuery(String::new()))
    }

    pub fn set_group_by(&self, group_by: LibraryGroupBy) -> Result<(), AppError> {
        self.send(AppCommand::SetGroupBy(group_by))
    }

    pub fn toggle_sort(&self, attribute: TrackSortAttribute) -> Result<(), AppError> {
        self.send(AppCommand::ToggleSort(attribute))
    }

    pub fn select_track(&self, track_id: impl Into<TrackId>) -> Result<(), AppError> {
        self.send(AppCommand::SelectTrack(track_id.into()))
    }

    pub fn activate_track_from_view(
        &self,
        track_id: impl Into<TrackId>,
        shuffling: bool,
    ) -> Result<(), AppError> {
        self.send(AppCommand::ActivateTrackFromView {
            track_id: track_id.into(),
            shuffling,
        })
    }

    pub fn activate_tracklist_entry(&self, position: TrackListPosition) -> Result<(), AppError> {
        self.send(AppCommand::ActivateTracklistEntry(position))
    }

    pub fn play_track(&self, track_id: impl Into<TrackId>) -> Result<(), AppError> {
        self.send(AppCommand::PlayTrack(track_id.into()))
    }

    pub fn toggle_playback(&self) -> Result<(), AppError> {
        self.send(AppCommand::TogglePlayback)
    }

    pub fn snap_tracklist_to_current(&self) -> Result<(), AppError> {
        self.send(AppCommand::SnapTracklistToCurrent)
    }

    pub fn clear_tracklist(&self) -> Result<(), AppError> {
        self.send(AppCommand::ClearTracklist)
    }

    pub fn previous_playback(&self) -> Result<(), AppError> {
        self.send(AppCommand::Previous)
    }

    pub fn seek_playback(&self, position_ms: u64) -> Result<(), AppError> {
        self.send(AppCommand::Seek(position_ms))
    }

    pub fn skip_playback(&self) -> Result<(), AppError> {
        self.send(AppCommand::Skip)
    }

    pub fn restart_current_track(&self) -> Result<(), AppError> {
        self.send(AppCommand::RestartCurrentTrack)
    }

    pub fn refresh_library(&self) -> Result<(), AppError> {
        self.send(AppCommand::RefreshLibrary)
    }

    pub fn toggle_album_sort(&self, attribute: AlbumSortAttribute) -> Result<(), AppError> {
        self.send(AppCommand::ToggleAlbumSort(attribute))
    }

    pub fn view_album(&self, index: usize) -> Result<(), AppError> {
        self.send(AppCommand::ViewAlbum(index))
    }

    pub fn back_from_album(&self) -> Result<(), AppError> {
        self.send(AppCommand::BackFromAlbum)
    }

    fn send(&self, command: AppCommand) -> Result<(), AppError> {
        self.inner
            .commands
            .send(command)
            .map_err(|_| AppError::new("application controller is no longer running"))
    }
}

impl TrackListGenerator<TrackKey> for AppTrackListGenerator {
    fn len(&self) -> usize {
        match self {
            Self::Sequential(generator) => generator.len(),
            Self::Shuffled(generator) => generator.len(),
        }
    }

    fn track_at(&self, index: usize) -> Option<TrackKey> {
        match self {
            Self::Sequential(generator) => generator.track_at(index),
            Self::Shuffled(generator) => generator.track_at(index),
        }
    }
}

impl AppController {
    async fn bootstrap(
        catalog: Arc<CatalogEngine<LibsqlStore>>,
        playback: Arc<PlaybackService<CatalogEngine<LibsqlStore>>>,
        playback_events: broadcast::Receiver<PlaybackEvent>,
        commands: mpsc::UnboundedReceiver<AppCommand>,
        player_view: watch::Sender<Option<PlayerViewModel>>,
        library_view: watch::Sender<LibraryViewModel>,
        tracklist_view: watch::Sender<TracklistViewModel>,
        search_view: watch::Sender<SearchBarViewModel>,
        tags_view: watch::Sender<TagsViewModel>,
        status_view: watch::Sender<StatusViewModel>,
        artwork_cache_dir: PathBuf,
    ) -> Result<Self, AppError> {
        let mut this = Self {
            catalog,
            playback,
            playback_events,
            commands,
            player_view,
            library_view,
            tracklist_view,
            search_view,
            tags_view,
            status_view,
            artwork_cache_dir,
            state: ProjectionState {
                library_query: LibraryViewQuery {
                    sort_attribute: TrackSortAttribute::Artist,
                    sort_ascending: true,
                    ..LibraryViewQuery::default()
                },
                album_sort_attribute: AlbumSortAttribute::Artist,
                album_sort_ascending: true,
                ..ProjectionState::default()
            },
            last_player_view: None,
            last_library_view: LibraryViewModel::default(),
            last_tracklist_view: TracklistViewModel::default(),
            last_search_view: SearchBarViewModel::default(),
            last_tags_view: TagsViewModel::default(),
            last_status_view: StatusViewModel::default(),
        };

        this.refresh_playback_state().await?;
        this.refresh_library_rows().await?;
        this.refresh_album_rows().await?;
        this.refresh_artist_rows().await?;
        this.publish_if_changed(DirtyViews::all());
        Ok(this)
    }

    async fn run(mut self) {
        let mut playback_tick = tokio::time::interval(Duration::from_millis(500));
        playback_tick.set_missed_tick_behavior(MissedTickBehavior::Skip);

        let mut library_tick = tokio::time::interval(Duration::from_secs(1));
        library_tick.set_missed_tick_behavior(MissedTickBehavior::Skip);

        loop {
            tokio::select! {
                command = self.commands.recv() => {
                    let Some(command) = command else {
                        break;
                    };
                    let dirty = self.handle_command(command).await;
                    self.publish_if_changed(dirty);
                }
                _ = playback_tick.tick() => {
                    let before = self.library_selection_signature();
                    let result = self.refresh_playback_state().await;
                    let mut dirty = DirtyViews::player();
                    if self.library_selection_signature() != before {
                        dirty = dirty.with_library();
                    }
                    if self.capture_result(result) {
                        dirty = dirty.with_status();
                    }
                    self.publish_if_changed(dirty);
                }
                event = self.playback_events.recv() => {
                    match event {
                        Ok(event) => {
                            let dirty = self.handle_playback_event(event).await;
                            self.publish_if_changed(dirty);
                        }
                        Err(broadcast::error::RecvError::Lagged(_)) => {
                            let before = self.library_selection_signature();
                            let result = self.refresh_playback_state().await;
                            let mut dirty = DirtyViews::player();
                            if self.library_selection_signature() != before {
                                dirty = dirty.with_library();
                            }
                            if self.capture_result(result) {
                                dirty = dirty.with_status();
                            }
                            self.publish_if_changed(dirty);
                        }
                        Err(broadcast::error::RecvError::Closed) => break,
                    }
                }
                _ = library_tick.tick() => {
                    let result = self.refresh_active_library_projection().await;
                    let mut dirty = DirtyViews::library();
                    if self.capture_result(result) {
                        dirty = dirty.with_status();
                    }
                    self.publish_if_changed(dirty);
                }
            }
        }
    }

    async fn handle_command(&mut self, command: AppCommand) -> DirtyViews {
        let (result, mut dirty) = match command {
            AppCommand::SetSearchQuery(query) => {
                self.state.library_query.search_query = query;
                self.state.selected_album_index = None;
                let r = self.refresh_library_rows().await;
                let r2 = self.refresh_album_rows().await;
                let r3 = self.refresh_artist_rows().await;
                (r.and(r2).and(r3), DirtyViews::library().with_search())
            }
            AppCommand::SetGroupBy(group_by) => {
                self.state.library_query.group_by = group_by;
                self.state.selected_album_index = None;
                let r = self.refresh_album_rows().await;
                let r2 = self.refresh_artist_rows().await;
                (r.and(r2), DirtyViews::library())
            }
            AppCommand::ToggleAlbumSort(attribute) => {
                if self.state.album_sort_attribute == attribute {
                    self.state.album_sort_ascending = !self.state.album_sort_ascending;
                } else {
                    self.state.album_sort_attribute = attribute;
                    self.state.album_sort_ascending = true;
                }
                (self.refresh_album_rows().await, DirtyViews::library())
            }
            AppCommand::ViewAlbum(index) => {
                self.state.selected_album_index = Some(index);
                (Ok(()), DirtyViews::library())
            }
            AppCommand::BackFromAlbum => {
                self.state.selected_album_index = None;
                (Ok(()), DirtyViews::library())
            }
            AppCommand::ToggleSort(attribute) => {
                if self.state.library_query.sort_attribute == attribute {
                    self.state.library_query.sort_ascending =
                        !self.state.library_query.sort_ascending;
                } else {
                    self.state.library_query.sort_attribute = attribute;
                    self.state.library_query.sort_ascending = true;
                }
                (self.refresh_library_rows().await, DirtyViews::library())
            }
            AppCommand::SelectTrack(track_id) => {
                self.state.selected_track_id = Some(track_id);
                (Ok(()), DirtyViews::library())
            }
            AppCommand::ActivateTrackFromView {
                track_id,
                shuffling,
            } => (
                self.activate_track_from_view(track_id, shuffling).await,
                DirtyViews::player().with_library().with_tracklist(),
            ),
            AppCommand::ActivateTracklistEntry(position) => (
                self.activate_tracklist_entry(position).await,
                DirtyViews::player().with_library().with_tracklist(),
            ),
            AppCommand::PlayTrack(track_id) => {
                self.state.selected_track_id = Some(track_id.clone());
                let result = match self.playback.play_track(track_id).await {
                    Ok(snapshot) => {
                        self.state.playback_snapshot = snapshot;
                        self.sync_selection_to_playback();
                        match self.refresh_artwork_path().await {
                            Ok(()) => self.refresh_tracklist_preview().await,
                            Err(error) => Err(error),
                        }
                    }
                    Err(error) => Err(AppError::from(error)),
                };
                (result, DirtyViews::player().with_library().with_tracklist())
            }
            AppCommand::TogglePlayback => {
                let result = match self.toggle_playback().await {
                    Ok(snapshot) => {
                        self.state.playback_snapshot = snapshot;
                        self.sync_selection_to_playback();
                        self.refresh_artwork_path().await
                    }
                    Err(error) => Err(error),
                };
                (result, DirtyViews::player())
            }
            AppCommand::SnapTracklistToCurrent => (
                self.snap_tracklist_to_current().await,
                DirtyViews::tracklist(),
            ),
            AppCommand::ClearTracklist => {
                self.state.tracklist = None;
                self.state.tracklist_preview_start = 0;
                self.state.tracklist_preview.clear();
                (Ok(()), DirtyViews::tracklist())
            }
            AppCommand::Previous => (
                self.previous_track().await,
                DirtyViews::player().with_library().with_tracklist(),
            ),
            AppCommand::Seek(position_ms) => {
                let result = match self.playback.seek(position_ms).await {
                    Ok(snapshot) => {
                        self.state.playback_snapshot = snapshot;
                        self.refresh_artwork_path().await
                    }
                    Err(error) => Err(AppError::from(error)),
                };
                (result, DirtyViews::player())
            }
            AppCommand::Skip => {
                let result = match self.advance_tracklist_cursor().await {
                    Ok(Some(next_track_id)) => {
                        match self.playback.play_track(next_track_id).await {
                            Ok(snapshot) => {
                                self.state.playback_snapshot = snapshot;
                                self.sync_selection_to_playback();
                                match self.refresh_artwork_path().await {
                                    Ok(()) => self.refresh_tracklist_preview().await,
                                    Err(error) => Err(error),
                                }
                            }
                            Err(error) => Err(AppError::from(error)),
                        }
                    }
                    Ok(None) => match self.playback.skip().await {
                        Ok(snapshot) => {
                            self.state.playback_snapshot = snapshot;
                            self.sync_selection_to_playback();
                            self.refresh_artwork_path().await
                        }
                        Err(error) => Err(AppError::from(error)),
                    },
                    Err(error) => Err(error),
                };
                (result, DirtyViews::player().with_library().with_tracklist())
            }
            AppCommand::RestartCurrentTrack => {
                let result = match self.playback.seek(0).await {
                    Ok(snapshot) => {
                        self.state.playback_snapshot = snapshot;
                        self.refresh_artwork_path().await
                    }
                    Err(error) => Err(AppError::from(error)),
                };
                (result, DirtyViews::player())
            }
            AppCommand::RefreshLibrary => {
                let r1 = self.refresh_library_rows().await;
                let r2 = self.refresh_album_rows().await;
                let r3 = self.refresh_artist_rows().await;
                let r4 = self.refresh_tracklist_preview().await;
                (
                    r1.and(r2).and(r3).and(r4),
                    DirtyViews::library().with_tracklist(),
                )
            }
        };

        if self.capture_result(result) {
            dirty = dirty.with_status();
        }

        dirty
    }

    async fn handle_playback_event(&mut self, event: PlaybackEvent) -> DirtyViews {
        let before = self.library_selection_signature();
        let (result, mut dirty) = match event {
            PlaybackEvent::Finished { .. } => match self.advance_tracklist_cursor().await {
                Ok(Some(next_track_id)) => {
                    let result = async {
                        let snapshot = self.playback.play_track(next_track_id).await?;
                        self.state.playback_snapshot = snapshot;
                        self.sync_selection_to_playback();
                        self.refresh_artwork_path().await?;
                        self.refresh_tracklist_preview().await
                    }
                    .await;
                    (result, DirtyViews::player().with_library().with_tracklist())
                }
                Ok(None) => (self.refresh_playback_state().await, DirtyViews::player()),
                Err(error) => (Err(error), DirtyViews::player().with_tracklist()),
            },
            PlaybackEvent::Started { .. }
            | PlaybackEvent::Resumed { .. }
            | PlaybackEvent::Paused { .. }
            | PlaybackEvent::Seeked { .. }
            | PlaybackEvent::Skipped { .. }
            | PlaybackEvent::Stopped { .. }
            | PlaybackEvent::QueueReplaced { .. }
            | PlaybackEvent::MetricsRecorded { .. } => {
                (self.refresh_playback_state().await, DirtyViews::player())
            }
            PlaybackEvent::Error { message, .. } => {
                self.state.last_error = Some(message);
                (Ok(()), DirtyViews::status())
            }
        };

        if self.library_selection_signature() != before {
            dirty = dirty.with_library();
        }
        if self.capture_result(result) {
            dirty = dirty.with_status();
        }
        dirty
    }

    async fn previous_track(&mut self) -> Result<(), AppError> {
        let snapshot = self.playback.snapshot().await?;
        self.state.playback_snapshot = snapshot.clone();

        let should_rewind_tracklist = snapshot.position_ms <= PREVIOUS_TRACK_THRESHOLD_MS;
        if should_rewind_tracklist {
            if let Some(previous_track_id) = self.rewind_tracklist_cursor().await? {
                self.state.playback_snapshot = self.playback.play_track(previous_track_id).await?;
                self.sync_selection_to_playback();
                self.refresh_artwork_path().await?;
                return self.refresh_tracklist_preview().await;
            }
        }

        self.state.playback_snapshot = self.playback.seek(0).await?;
        self.refresh_artwork_path().await?;
        self.refresh_tracklist_preview().await
    }

    async fn snap_tracklist_to_current(&mut self) -> Result<(), AppError> {
        if self.state.tracklist.is_none() {
            return Ok(());
        }

        self.state.tracklist_preview_start = self
            .state
            .tracklist
            .as_ref()
            .and_then(TrackList::current_flat_index)
            .unwrap_or_default();
        self.refresh_tracklist_preview().await
    }

    async fn toggle_playback(&self) -> Result<PlaybackSnapshot, AppError> {
        let snapshot = self.playback.snapshot().await?;

        match snapshot.status {
            PlaybackStatus::Playing => self.playback.pause().await.map_err(AppError::from),
            PlaybackStatus::Paused => self.playback.play().await.map_err(AppError::from),
            PlaybackStatus::Stopped => {
                let track_id = self
                    .state
                    .selected_track_id
                    .clone()
                    .or(snapshot.selected_track_id)
                    .ok_or_else(|| {
                        AppError::new("cannot start playback without a selected track")
                    })?;

                self.playback
                    .play_track(track_id)
                    .await
                    .map_err(AppError::from)
            }
        }
    }

    async fn refresh_playback_state(&mut self) -> Result<(), AppError> {
        self.state.playback_snapshot = self.playback.snapshot().await?;
        self.sync_selection_to_playback();
        self.refresh_artwork_path().await
    }

    async fn refresh_library_rows(&mut self) -> Result<(), AppError> {
        let all_tracks = self.catalog.list_tracks().await?;
        let (track_catalog, track_keys_by_id) = build_track_lookup(&all_tracks);
        self.state.track_catalog = track_catalog;
        self.state.track_keys_by_id = track_keys_by_id;

        let mut tracks = self
            .catalog
            .search_tracks(&self.state.library_query.search_query)
            .await?;
        sort_tracks(
            &mut tracks,
            self.state.library_query.sort_attribute,
            self.state.library_query.sort_ascending,
        );

        let playback_selected = self.state.playback_snapshot.selected_track_id.clone();
        self.state.selected_track_id = self
            .state
            .selected_track_id
            .clone()
            .filter(|track_id| tracks.iter().any(|track| track.id == *track_id))
            .or(playback_selected
                .filter(|track_id| tracks.iter().any(|track| track.id == *track_id)))
            .or_else(|| tracks.first().map(|track| track.id.clone()));

        let mut rows = Vec::with_capacity(tracks.len());
        for track in tracks {
            let availability = self.track_availability(&track).await?;
            rows.push(TrackRowViewModel {
                id: track.id,
                title: track.title,
                album: track.album_title.unwrap_or_else(|| "-".to_owned()),
                artist: track.artist_name,
                disc_number: track.disc_number,
                track_number: track.track_number,
                duration_label: track
                    .duration_seconds
                    .map(|value| format_seconds(u64::from(value)))
                    .unwrap_or_else(|| "--:--".to_owned()),
                availability,
                is_selected: false,
                is_current: false,
            });
        }

        self.state.library_rows = rows;
        Ok(())
    }

    async fn refresh_album_rows(&mut self) -> Result<(), AppError> {
        let tracks = self
            .catalog
            .search_tracks(&self.state.library_query.search_query)
            .await?;

        // Group tracks by album key
        let mut album_map: BTreeMap<String, (Option<AlbumId>, String, String, Track, usize)> =
            BTreeMap::new();
        for track in &tracks {
            let key = track
                .album_id
                .as_ref()
                .map(|id| id.0.clone())
                .unwrap_or_else(|| track.album_title.as_deref().unwrap_or("-").to_lowercase());

            let entry = album_map.entry(key).or_insert_with(|| {
                (
                    track.album_id.clone(),
                    track.album_title.clone().unwrap_or_else(|| "-".to_owned()),
                    track.artist_name.clone(),
                    track.clone(),
                    0,
                )
            });
            entry.4 += 1;
        }

        let mut albums = Vec::with_capacity(album_map.len());
        for (_key, (album_id, album_title, artist_name, track, track_count)) in album_map {
            let artwork_path = self.resolve_artwork_for_track(&track).await?;
            albums.push(AlbumViewModel {
                album_id,
                album_title,
                artist_name,
                artwork_path,
                track_count,
            });
        }

        sort_albums(
            &mut albums,
            self.state.album_sort_attribute,
            self.state.album_sort_ascending,
        );

        self.state.album_rows = albums;
        // Reset selected album if it's out of bounds
        if let Some(idx) = self.state.selected_album_index {
            if idx >= self.state.album_rows.len() {
                self.state.selected_album_index = None;
            }
        }
        Ok(())
    }

    async fn refresh_artist_rows(&mut self) -> Result<(), AppError> {
        let tracks = self
            .catalog
            .search_tracks(&self.state.library_query.search_query)
            .await?;

        let mut artist_map: BTreeMap<tape_core::ArtistId, (ArtistViewModel, BTreeSet<String>)> =
            BTreeMap::new();
        for track in tracks {
            let entry = artist_map
                .entry(track.artist_id.clone())
                .or_insert_with(|| {
                    (
                        ArtistViewModel {
                            artist_id: track.artist_id.clone(),
                            artist_name: track.artist_name.clone(),
                            album_count: 0,
                            track_count: 0,
                        },
                        BTreeSet::new(),
                    )
                });

            entry.0.track_count += 1;
            if let Some(album_key) = track
                .album_id
                .as_ref()
                .map(|id| id.0.clone())
                .or_else(|| track.album_title.clone())
            {
                entry.1.insert(album_key);
            }
        }

        let rows = artist_map.into_values().collect::<Vec<_>>();
        let mut rows = rows
            .into_iter()
            .map(|(mut artist, albums)| {
                artist.album_count = albums.len();
                artist
            })
            .collect::<Vec<_>>();
        rows.sort_by(|left, right| left.artist_name.cmp(&right.artist_name));
        self.state.artist_rows = rows;
        Ok(())
    }

    async fn refresh_active_library_projection(&mut self) -> Result<(), AppError> {
        let tracks = self.refresh_library_rows().await;
        let grouped = match self.state.library_query.group_by {
            LibraryGroupBy::Track => Ok(()),
            LibraryGroupBy::Album => self.refresh_album_rows().await,
            LibraryGroupBy::Artist => self.refresh_artist_rows().await,
        };

        tracks.and(grouped)
    }

    async fn resolve_artwork_for_track(&self, track: &Track) -> Result<Option<PathBuf>, AppError> {
        if let Some(blob_id) = &track.cover_art {
            let linked_cover_path = self
                .catalog
                .store()
                .read_blob_entry(blob_id)
                .await?
                .and_then(|entry| entry.local_path)
                .filter(|path| path.exists());

            if linked_cover_path.is_some() {
                return Ok(linked_cover_path);
            }
        }

        let audio_path = self.local_track_path(track).await?;
        Ok(audio_path.and_then(|path| {
            resolve_track_artwork_path(&track.blob_id, &path, &self.artwork_cache_dir)
        }))
    }

    async fn local_track_path(&self, track: &Track) -> Result<Option<PathBuf>, AppError> {
        let local_path = match &track.source {
            TrackSource::LocalFile { path } => Some(path.clone()),
            TrackSource::CachedBlob { .. }
            | TrackSource::RemoteBlob { .. }
            | TrackSource::Missing => self
                .catalog
                .store()
                .read_blob_entry(&track.blob_id)
                .await?
                .and_then(|entry| entry.local_path),
        };

        Ok(local_path.filter(|path| path.exists()))
    }

    async fn refresh_tracklist_preview(&mut self) -> Result<(), AppError> {
        let Some(tracklist) = &self.state.tracklist else {
            self.state.tracklist_preview.clear();
            return Ok(());
        };

        let start_index = self
            .state
            .tracklist_preview_start
            .min(tracklist.len().saturating_sub(1));

        self.state.tracklist_preview_start = start_index;
        self.state.tracklist_preview = tracklist
            .preview(start_index, TRACKLIST_PREVIEW_LEN)
            .into_iter()
            .map(|entry| {
                let metadata = self.track_metadata(entry.track);
                TracklistEntryViewModel {
                    id: metadata
                        .map(|metadata| metadata.id.clone())
                        .unwrap_or_else(|| TrackId::from("<missing>")),
                    title: metadata
                        .map(|metadata| metadata.title.clone())
                        .unwrap_or_else(|| "<missing>".to_owned()),
                    artist: metadata
                        .map(|metadata| metadata.artist.clone())
                        .unwrap_or_else(|| "-".to_owned()),
                    kind: tracklist_entry_kind(entry.position),
                    position: entry.position,
                }
            })
            .collect();

        Ok(())
    }

    async fn track_availability(&self, track: &Track) -> Result<TrackAvailability, AppError> {
        let blob_entry = self.catalog.store().read_blob_entry(&track.blob_id).await?;

        if let Some(entry) = blob_entry {
            return Ok(match entry.status {
                BlobCacheStatus::Present => TrackAvailability::ReadyLocal,
                BlobCacheStatus::Downloading => TrackAvailability::Downloading,
                BlobCacheStatus::Missing => TrackAvailability::Missing,
            });
        }

        Ok(match track.source {
            TrackSource::LocalFile { .. } => TrackAvailability::ReadyLocal,
            TrackSource::RemoteBlob { .. } => TrackAvailability::RemoteOnly,
            TrackSource::CachedBlob { .. } | TrackSource::Missing => TrackAvailability::Missing,
        })
    }

    async fn refresh_artwork_path(&mut self) -> Result<(), AppError> {
        let Some(track_id) = self
            .state
            .playback_snapshot
            .current_track
            .as_ref()
            .map(|track| track.track_id.clone())
        else {
            self.state.artwork_path = None;
            return Ok(());
        };

        let Some(track) = self.catalog.track(&track_id).await? else {
            self.state.artwork_path = None;
            return Ok(());
        };

        self.state.artwork_path = self.resolve_artwork_for_track(&track).await?;
        Ok(())
    }

    fn sync_selection_to_playback(&mut self) {
        if let Some(track_id) = &self.state.playback_snapshot.selected_track_id {
            self.state.selected_track_id = Some(track_id.clone());
        }
    }

    async fn activate_track_from_view(
        &mut self,
        track_id: TrackId,
        shuffling: bool,
    ) -> Result<(), AppError> {
        let snapshot = self.playback.snapshot().await?;
        self.state.playback_snapshot = snapshot.clone();
        self.state.selected_track_id = Some(track_id.clone());

        match self.state.tracklist.as_mut() {
            None => {
                self.state.tracklist =
                    Some(self.build_tracklist_from_view(&track_id, shuffling).await?);
                self.state.tracklist_preview_start = self
                    .state
                    .tracklist
                    .as_ref()
                    .and_then(TrackList::current_flat_index)
                    .unwrap_or_default();
            }
            Some(tracklist) => {
                let track_key = self
                    .state
                    .track_keys_by_id
                    .get(&track_id)
                    .copied()
                    .ok_or_else(|| AppError::new(format!("unknown track {}", track_id.0)))?;

                if tracklist.current() != Some(track_key) {
                    tracklist.play_now(track_key);
                }
            }
        }

        self.state.playback_snapshot = self.playback.play_track(track_id).await?;
        self.sync_selection_to_playback();
        self.refresh_artwork_path().await?;
        self.refresh_tracklist_preview().await
    }

    async fn activate_tracklist_entry(
        &mut self,
        position: TrackListPosition,
    ) -> Result<(), AppError> {
        let Some(tracklist) = self.state.tracklist.as_mut() else {
            return Ok(());
        };
        let Some(track_key) = tracklist.click(position.index, position.at) else {
            return Ok(());
        };
        let track_id = self.track_id_for_key(track_key)?;

        self.state.selected_track_id = Some(track_id.clone());
        self.state.playback_snapshot = self.playback.play_track(track_id).await?;
        self.sync_selection_to_playback();
        self.refresh_artwork_path().await?;
        self.refresh_tracklist_preview().await
    }

    async fn build_tracklist_from_view(
        &mut self,
        track_id: &TrackId,
        shuffling: bool,
    ) -> Result<AppTrackList, AppError> {
        let mut tracks = self
            .catalog
            .search_tracks(&self.state.library_query.search_query)
            .await?;
        sort_tracks(
            &mut tracks,
            self.state.library_query.sort_attribute,
            self.state.library_query.sort_ascending,
        );

        build_tracklist_from_view(
            &tracks,
            &self.state.track_keys_by_id,
            track_id,
            &self.state.library_query,
            shuffling,
        )
        .ok_or_else(|| {
            AppError::new(format!(
                "track {} is not visible in the current view",
                track_id.0
            ))
        })
    }

    async fn advance_tracklist_cursor(&mut self) -> Result<Option<TrackId>, AppError> {
        self.state
            .tracklist
            .as_mut()
            .and_then(TrackList::next)
            .map(|track_key| self.track_id_for_key(track_key))
            .transpose()
    }

    async fn rewind_tracklist_cursor(&mut self) -> Result<Option<TrackId>, AppError> {
        self.state
            .tracklist
            .as_mut()
            .and_then(TrackList::previous)
            .map(|track_key| self.track_id_for_key(track_key))
            .transpose()
    }

    fn publish_if_changed(&mut self, dirty: DirtyViews) {
        if dirty.player {
            let player_view = self.build_player_view_model();
            if player_view != self.last_player_view {
                self.last_player_view = player_view.clone();
                let _ = self.player_view.send(player_view);
            }
        }

        if dirty.library {
            let library_view = self.build_library_view_model();
            if library_view != self.last_library_view {
                self.last_library_view = library_view.clone();
                let _ = self.library_view.send(library_view);
            }
        }

        if dirty.tracklist {
            let tracklist_view = self.build_tracklist_view_model();
            if tracklist_view != self.last_tracklist_view {
                self.last_tracklist_view = tracklist_view.clone();
                let _ = self.tracklist_view.send(tracklist_view);
            }
        }

        if dirty.search {
            let search_view = self.build_search_view_model();
            if search_view != self.last_search_view {
                self.last_search_view = search_view.clone();
                let _ = self.search_view.send(search_view);
            }
        }

        if dirty.tags {
            let tags_view = self.build_tags_view_model();
            if tags_view != self.last_tags_view {
                self.last_tags_view = tags_view.clone();
                let _ = self.tags_view.send(tags_view);
            }
        }

        if dirty.status {
            let status_view = self.build_status_view_model();
            if status_view != self.last_status_view {
                self.last_status_view = status_view.clone();
                let _ = self.status_view.send(status_view);
            }
        }
    }

    fn build_player_view_model(&self) -> Option<PlayerViewModel> {
        let current_track = self.state.playback_snapshot.current_track.as_ref()?;

        Some(PlayerViewModel {
            track_id: Some(current_track.track_id.clone()),
            title: current_track.title.clone(),
            artist: current_track.artist_name.clone(),
            status: self.state.playback_snapshot.status,
            position_ms: self.state.playback_snapshot.position_ms,
            duration_ms: current_track.duration_ms,
            artwork_path: self.state.artwork_path.clone(),
        })
    }

    fn build_library_view_model(&self) -> LibraryViewModel {
        let tracks = self.build_library_track_rows();
        let data = match self.state.library_query.group_by {
            LibraryGroupBy::Track => LibraryData::Track(TrackData {
                total_count: tracks.len(),
                visible_range: 0..tracks.len(),
                rows: tracks,
                sort_attribute: self.state.library_query.sort_attribute,
                sort_ascending: self.state.library_query.sort_ascending,
            }),
            LibraryGroupBy::Album => {
                if let Some(album_index) = self.state.selected_album_index {
                    let album = self.state.album_rows.get(album_index).cloned();
                    let album_tracks = album
                        .as_ref()
                        .map(|album| {
                            tracks
                                .iter()
                                .filter(|track| track.album == album.album_title)
                                .cloned()
                                .collect::<Vec<_>>()
                        })
                        .unwrap_or_default();

                    LibraryData::AlbumDetail(AlbumDetailViewModel {
                        album_index,
                        album,
                        tracks: album_tracks,
                    })
                } else {
                    LibraryData::Album(AlbumData {
                        total_count: self.state.album_rows.len(),
                        visible_range: 0..self.state.album_rows.len(),
                        rows: self.state.album_rows.clone(),
                        sort_attribute: self.state.album_sort_attribute,
                        sort_ascending: self.state.album_sort_ascending,
                    })
                }
            }
            LibraryGroupBy::Artist => LibraryData::Artist(ArtistData {
                total_count: self.state.artist_rows.len(),
                visible_range: 0..self.state.artist_rows.len(),
                rows: self.state.artist_rows.clone(),
            }),
        };

        LibraryViewModel {
            header: build_library_header(self.state.library_query.group_by),
            selected_track_id: self.state.selected_track_id.clone(),
            data,
        }
    }

    fn build_tracklist_view_model(&self) -> TracklistViewModel {
        let total_count = self.state.tracklist.as_ref().map_or(0, TrackList::len);
        let start = self.state.tracklist_preview_start.min(total_count);
        let end = start.saturating_add(self.state.tracklist_preview.len());

        TracklistViewModel {
            total_count,
            visible_range: start..end,
            rows: self.state.tracklist_preview.clone(),
        }
    }

    fn build_search_view_model(&self) -> SearchBarViewModel {
        SearchBarViewModel {
            query: self.state.library_query.search_query.clone(),
        }
    }

    fn build_tags_view_model(&self) -> TagsViewModel {
        TagsViewModel::default()
    }

    fn build_status_view_model(&self) -> StatusViewModel {
        StatusViewModel {
            last_error: self.state.last_error.clone(),
        }
    }

    fn build_library_track_rows(&self) -> Vec<TrackRowViewModel> {
        let current_track_id = self.state.playback_snapshot.selected_track_id.as_ref();
        let selected_track_id = self.state.selected_track_id.as_ref();

        self.state
            .library_rows
            .iter()
            .cloned()
            .map(|mut row| {
                row.is_selected = selected_track_id.is_some_and(|track_id| *track_id == row.id);
                row.is_current = current_track_id.is_some_and(|track_id| *track_id == row.id);
                row
            })
            .collect()
    }

    fn library_selection_signature(&self) -> (Option<TrackId>, Option<TrackId>) {
        (
            self.state.selected_track_id.clone(),
            self.state.playback_snapshot.selected_track_id.clone(),
        )
    }

    fn capture_result(&mut self, result: Result<(), AppError>) -> bool {
        let previous = self.state.last_error.clone();
        match result {
            Ok(()) => self.state.last_error = None,
            Err(error) => self.state.last_error = Some(error.message),
        }
        self.state.last_error != previous
    }

    fn track_metadata(&self, key: TrackKey) -> Option<&TrackMetadata> {
        self.state.track_catalog.get(key.0)
    }

    fn track_id_for_key(&self, key: TrackKey) -> Result<TrackId, AppError> {
        self.track_metadata(key)
            .map(|metadata| metadata.id.clone())
            .ok_or_else(|| AppError::new(format!("unknown track key {}", key.0)))
    }
}

impl From<StoreError> for AppError {
    fn from(error: StoreError) -> Self {
        Self::new(error.message)
    }
}

impl From<CatalogError> for AppError {
    fn from(error: CatalogError) -> Self {
        Self::new(format!("{error:?}"))
    }
}

impl From<PlaybackError> for AppError {
    fn from(error: PlaybackError) -> Self {
        Self::new(error.message)
    }
}

fn sort_albums(albums: &mut [AlbumViewModel], attribute: AlbumSortAttribute, ascending: bool) {
    albums.sort_by(|a, b| {
        let ordering = match attribute {
            AlbumSortAttribute::Name => a
                .album_title
                .to_lowercase()
                .cmp(&b.album_title.to_lowercase()),
            AlbumSortAttribute::Artist => a
                .artist_name
                .to_lowercase()
                .cmp(&b.artist_name.to_lowercase())
                .then_with(|| {
                    a.album_title
                        .to_lowercase()
                        .cmp(&b.album_title.to_lowercase())
                }),
        };
        if ascending {
            ordering
        } else {
            ordering.reverse()
        }
    });
}

fn sort_tracks(tracks: &mut [Track], attribute: TrackSortAttribute, ascending: bool) {
    tracks.sort_by(|left, right| {
        let order = match attribute {
            TrackSortAttribute::Title => normalized(&left.title).cmp(&normalized(&right.title)),
            TrackSortAttribute::Album => normalized_optional(&left.album_title)
                .cmp(&normalized_optional(&right.album_title))
                .then_with(|| normalized(&left.title).cmp(&normalized(&right.title))),
            TrackSortAttribute::Artist => normalized(&left.artist_name)
                .cmp(&normalized(&right.artist_name))
                .then_with(|| normalized(&left.title).cmp(&normalized(&right.title))),
            TrackSortAttribute::Duration => left
                .duration_seconds
                .unwrap_or_default()
                .cmp(&right.duration_seconds.unwrap_or_default())
                .then_with(|| normalized(&left.title).cmp(&normalized(&right.title))),
        };

        if ascending { order } else { order.reverse() }
    });
}

fn build_track_lookup(tracks: &[Track]) -> (Vec<TrackMetadata>, BTreeMap<TrackId, TrackKey>) {
    let catalog = tracks
        .iter()
        .map(|track| TrackMetadata {
            id: track.id.clone(),
            title: track.title.clone(),
            artist: track.artist_name.clone(),
        })
        .collect::<Vec<_>>();

    let by_id = catalog
        .iter()
        .enumerate()
        .map(|(index, metadata)| (metadata.id.clone(), TrackKey(index)))
        .collect();

    (catalog, by_id)
}

fn tracklist_entry_kind(position: Option<TrackListPosition>) -> TracklistEntryKind {
    match position.map(|position| position.at) {
        Some(TracklistAt::History) => TracklistEntryKind::History,
        Some(TracklistAt::Added) => TracklistEntryKind::Manual,
        Some(TracklistAt::Generated) => TracklistEntryKind::Generated,
        None => TracklistEntryKind::Current,
    }
}

fn build_library_header(group_by: LibraryGroupBy) -> LibraryHeaderViewModel {
    LibraryHeaderViewModel {
        groups: [
            Group::Track {
                selected: group_by == LibraryGroupBy::Track,
            },
            Group::Album {
                selected: group_by == LibraryGroupBy::Album,
            },
            Group::Artist {
                selected: group_by == LibraryGroupBy::Artist,
            },
        ],
    }
}

fn build_tracklist_from_view(
    tracks: &[Track],
    track_keys_by_id: &BTreeMap<TrackId, TrackKey>,
    selected_track_id: &TrackId,
    view: &LibraryViewQuery,
    shuffling: bool,
) -> Option<AppTrackList> {
    let selected_track = tracks.iter().find(|track| &track.id == selected_track_id)?;
    let group_scope = group_scope_for_track(selected_track, view.group_by);
    let scoped_tracks = filter_tracks_for_group_scope(tracks, &group_scope);
    let scoped_track_keys = scoped_tracks
        .iter()
        .map(|track| track_keys_by_id.get(&track.id).copied())
        .collect::<Option<Vec<_>>>()?;
    let selected_track_key = track_keys_by_id.get(selected_track_id).copied()?;
    let selected_index = scoped_track_keys
        .iter()
        .position(|track_key| *track_key == selected_track_key)?;

    let generator = if shuffling {
        AppTrackListGenerator::Shuffled(ShuffledGenerator::new(
            scoped_track_keys,
            selected_index,
            rand::random::<u64>(),
        )?)
    } else {
        AppTrackListGenerator::Sequential(SliceGenerator::new(scoped_track_keys))
    };

    let mut tracklist = TrackList::new(generator);
    let click_index = if shuffling { 0 } else { selected_index };
    tracklist.click(click_index, TracklistAt::Generated)?;
    Some(tracklist)
}

fn group_scope_for_track(track: &Track, group_by: LibraryGroupBy) -> TracklistGroupScope {
    match group_by {
        LibraryGroupBy::Track => TracklistGroupScope::WholeView,
        LibraryGroupBy::Album => TracklistGroupScope::Album {
            album_id: track.album_id.clone(),
            album_title: track.album_title.clone(),
        },
        LibraryGroupBy::Artist => TracklistGroupScope::Artist {
            artist_id: track.artist_id.clone(),
        },
    }
}

fn filter_tracks_for_group_scope(
    tracks: &[Track],
    group_scope: &TracklistGroupScope,
) -> Vec<Track> {
    tracks
        .iter()
        .filter(|track| matches_group_scope(track, group_scope))
        .cloned()
        .collect()
}

fn matches_group_scope(track: &Track, group_scope: &TracklistGroupScope) -> bool {
    match group_scope {
        TracklistGroupScope::WholeView => true,
        TracklistGroupScope::Album {
            album_id,
            album_title,
        } => match (&track.album_id, album_id) {
            (Some(left), Some(right)) => left == right,
            _ => normalized_optional(&track.album_title) == normalized_optional(album_title),
        },
        TracklistGroupScope::Artist { artist_id } => &track.artist_id == artist_id,
    }
}

fn normalized(value: &str) -> String {
    value.to_lowercase()
}

fn normalized_optional(value: &Option<String>) -> String {
    value.as_deref().map(normalized).unwrap_or_default()
}

fn format_seconds(value_seconds: u64) -> String {
    let minutes = value_seconds / 60;
    let seconds = value_seconds % 60;
    format!("{minutes:02}:{seconds:02}")
}

fn artwork_cache_dir_for_db(db_path: &Path) -> PathBuf {
    let stem = db_path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .filter(|stem| !stem.is_empty())
        .unwrap_or("catalog");
    db_path
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .join(format!("{stem}.artwork"))
}

fn resolve_track_artwork_path(
    track_blob_id: &BlobId,
    audio_path: &Path,
    artwork_cache_dir: &Path,
) -> Option<PathBuf> {
    resolve_embedded_artwork_path(track_blob_id, audio_path, artwork_cache_dir)
        .or_else(|| find_sidecar_artwork_path(audio_path))
}

fn resolve_embedded_artwork_path(
    track_blob_id: &BlobId,
    audio_path: &Path,
    artwork_cache_dir: &Path,
) -> Option<PathBuf> {
    let tagged_file = read_from_path(audio_path).ok()?;
    let tag = tagged_file
        .primary_tag()
        .or_else(|| tagged_file.first_tag())?;
    let picture = tag
        .get_picture_type(PictureType::CoverFront)
        .or_else(|| tag.pictures().first())?;
    let extension = picture
        .mime_type()
        .and_then(|mime_type| mime_type.ext())
        .unwrap_or("img");

    fs::create_dir_all(artwork_cache_dir).ok()?;

    let cache_key = track_blob_id
        .0
        .chars()
        .map(|ch| if ch.is_ascii_alphanumeric() { ch } else { '_' })
        .collect::<String>();
    let cached_path = artwork_cache_dir.join(format!("{cache_key}.{extension}"));

    if cached_path.exists() {
        return Some(cached_path);
    }

    fs::write(&cached_path, picture.data()).ok()?;
    Some(cached_path)
}

fn find_sidecar_artwork_path(audio_path: &Path) -> Option<PathBuf> {
    let parent = audio_path.parent()?;
    let candidates = ["folder", "cover", "front"];

    for entry in fs::read_dir(parent).ok()? {
        let entry = entry.ok()?;
        if !entry.file_type().ok()?.is_file() {
            continue;
        }

        let path = entry.path();
        let stem = path.file_stem()?.to_str()?.to_ascii_lowercase();
        let extension = path.extension()?.to_str()?.to_ascii_lowercase();

        if candidates.contains(&stem.as_str())
            && matches!(extension.as_str(), "jpg" | "jpeg" | "png")
        {
            return Some(path);
        }
    }

    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use tape_core::{ArtistId, BlobId, TrackSource};
    use tempfile::tempdir;

    fn track_index(tracks: &[Track]) -> (Vec<TrackMetadata>, BTreeMap<TrackId, TrackKey>) {
        build_track_lookup(tracks)
    }

    fn key_for_id(track_keys_by_id: &BTreeMap<TrackId, TrackKey>, id: &str) -> TrackKey {
        track_keys_by_id.get(&TrackId::from(id)).copied().unwrap()
    }

    fn id_for_key(track_catalog: &[TrackMetadata], key: TrackKey) -> TrackId {
        track_catalog[key.0].id.clone()
    }

    fn test_track(
        id: &str,
        title: &str,
        artist_id: &str,
        artist_name: &str,
        album_id: Option<&str>,
        album_title: Option<&str>,
    ) -> Track {
        Track {
            id: TrackId::from(id),
            blob_id: BlobId::from(format!("blob-{id}")),
            title: title.to_owned(),
            album_id: album_id.map(Into::into),
            album_title: album_title.map(str::to_owned),
            artist_id: ArtistId::from(artist_id),
            artist_name: artist_name.to_owned(),
            track_number: None,
            disc_number: None,
            release_year: None,
            duration_seconds: Some(180),
            tags: Vec::new(),
            source: TrackSource::Missing,
            cover_art: None,
            listen_count: 0,
            listening_seconds: 0,
        }
    }

    #[test]
    fn non_shuffle_track_view_keeps_tracks_above_selection_in_history() {
        let tracks = vec![
            test_track("a", "A", "artist-1", "Artist 1", None, None),
            test_track("b", "B", "artist-1", "Artist 1", None, None),
            test_track("c", "C", "artist-2", "Artist 2", None, None),
        ];
        let (track_catalog, track_keys_by_id) = track_index(&tracks);

        let mut tracklist = build_tracklist_from_view(
            &tracks,
            &track_keys_by_id,
            &TrackId::from("b"),
            &LibraryViewQuery {
                group_by: LibraryGroupBy::Track,
                ..LibraryViewQuery::default()
            },
            false,
        )
        .unwrap();

        assert_eq!(
            tracklist.current(),
            Some(key_for_id(&track_keys_by_id, "b"))
        );
        assert_eq!(tracklist.current_flat_index(), Some(1));
        assert_eq!(
            tracklist
                .previous()
                .map(|key| id_for_key(&track_catalog, key)),
            Some(TrackId::from("a"))
        );
        assert_eq!(
            tracklist.next().map(|key| id_for_key(&track_catalog, key)),
            Some(TrackId::from("b"))
        );
        assert_eq!(
            tracklist.next().map(|key| id_for_key(&track_catalog, key)),
            Some(TrackId::from("c"))
        );
    }

    #[test]
    fn album_group_limits_tracklist_to_clicked_album() {
        let tracks = vec![
            test_track(
                "a1",
                "A1",
                "artist-1",
                "Artist 1",
                Some("album-a"),
                Some("Album A"),
            ),
            test_track(
                "a2",
                "A2",
                "artist-1",
                "Artist 1",
                Some("album-a"),
                Some("Album A"),
            ),
            test_track(
                "b1",
                "B1",
                "artist-1",
                "Artist 1",
                Some("album-b"),
                Some("Album B"),
            ),
        ];
        let (track_catalog, track_keys_by_id) = track_index(&tracks);

        let mut tracklist = build_tracklist_from_view(
            &tracks,
            &track_keys_by_id,
            &TrackId::from("a1"),
            &LibraryViewQuery {
                group_by: LibraryGroupBy::Album,
                ..LibraryViewQuery::default()
            },
            false,
        )
        .unwrap();

        assert_eq!(
            tracklist.current(),
            Some(key_for_id(&track_keys_by_id, "a1"))
        );
        assert_eq!(tracklist.previous(), None);
        assert_eq!(
            tracklist.next().map(|key| id_for_key(&track_catalog, key)),
            Some(TrackId::from("a2"))
        );
        assert_eq!(tracklist.next(), None);
    }

    #[test]
    fn shuffle_keeps_clicked_track_first() {
        let tracks = vec![
            test_track("a", "A", "artist-1", "Artist 1", None, None),
            test_track("b", "B", "artist-1", "Artist 1", None, None),
            test_track("c", "C", "artist-1", "Artist 1", None, None),
        ];
        let (track_catalog, track_keys_by_id) = track_index(&tracks);

        let tracklist = build_tracklist_from_view(
            &tracks,
            &track_keys_by_id,
            &TrackId::from("b"),
            &LibraryViewQuery {
                group_by: LibraryGroupBy::Track,
                ..LibraryViewQuery::default()
            },
            true,
        )
        .unwrap();

        let preview = tracklist.preview(0, 4);
        let ids = preview
            .iter()
            .map(|entry| id_for_key(&track_catalog, entry.track))
            .collect::<Vec<_>>();

        assert_eq!(
            tracklist.current(),
            Some(key_for_id(&track_keys_by_id, "b"))
        );
        assert_eq!(ids.first().cloned(), Some(TrackId::from("b")));
        assert_eq!(ids.len(), 3);
        assert!(ids.contains(&TrackId::from("a")));
        assert!(ids.contains(&TrackId::from("b")));
        assert!(ids.contains(&TrackId::from("c")));
    }

    #[test]
    fn preview_marks_current_and_provides_click_targets() {
        let tracks = vec![
            test_track("a", "A", "artist-1", "Artist 1", None, None),
            test_track("b", "B", "artist-1", "Artist 1", None, None),
            test_track("c", "C", "artist-1", "Artist 1", None, None),
        ];
        let (track_catalog, track_keys_by_id) = track_index(&tracks);

        let mut tracklist = build_tracklist_from_view(
            &tracks,
            &track_keys_by_id,
            &TrackId::from("b"),
            &LibraryViewQuery {
                group_by: LibraryGroupBy::Track,
                ..LibraryViewQuery::default()
            },
            false,
        )
        .unwrap();
        tracklist.add_later(key_for_id(&track_keys_by_id, "a"));

        let preview = tracklist.preview(0, 5);
        assert_eq!(preview.len(), 4);
        assert_eq!(
            id_for_key(&track_catalog, preview[0].track),
            TrackId::from("a")
        );
        assert_eq!(
            preview[0].position,
            Some(TrackListPosition {
                at: TracklistAt::History,
                index: 0
            })
        );
        assert_eq!(
            tracklist_entry_kind(preview[0].position),
            TracklistEntryKind::History
        );
        assert_eq!(preview[1].position, None);
        assert_eq!(
            tracklist_entry_kind(preview[1].position),
            TracklistEntryKind::Current
        );
        assert_eq!(
            id_for_key(&track_catalog, preview[2].track),
            TrackId::from("a")
        );
        assert_eq!(
            preview[2].position,
            Some(TrackListPosition {
                at: TracklistAt::Added,
                index: 0
            })
        );
        assert_eq!(
            tracklist_entry_kind(preview[2].position),
            TracklistEntryKind::Manual
        );
        assert_eq!(
            id_for_key(&track_catalog, preview[3].track),
            TrackId::from("c")
        );
        assert_eq!(
            preview[3].position,
            Some(TrackListPosition {
                at: TracklistAt::Generated,
                index: 0
            })
        );
        assert_eq!(
            tracklist_entry_kind(preview[3].position),
            TracklistEntryKind::Generated
        );
    }

    #[test]
    fn tracklist_entry_view_model_derives_current_from_kind() {
        let current = TracklistEntryViewModel {
            id: TrackId::from("a"),
            title: "A".to_owned(),
            artist: "Artist 1".to_owned(),
            kind: TracklistEntryKind::Current,
            position: None,
        };
        let queued = TracklistEntryViewModel {
            id: TrackId::from("b"),
            title: "B".to_owned(),
            artist: "Artist 1".to_owned(),
            kind: TracklistEntryKind::Manual,
            position: Some(TrackListPosition {
                at: TracklistAt::Added,
                index: 0,
            }),
        };

        assert!(current.is_current());
        assert!(!queued.is_current());
    }

    #[test]
    fn sidecar_artwork_lookup_is_case_insensitive() {
        let directory = tempdir().unwrap();
        let audio_path = directory.path().join("track.mp3");
        let artwork_path = directory.path().join("Cover.JPEG");

        fs::write(&audio_path, b"not-a-real-audio-file").unwrap();
        fs::write(&artwork_path, b"not-a-real-image-file").unwrap();

        assert_eq!(find_sidecar_artwork_path(&audio_path), Some(artwork_path));
    }
}

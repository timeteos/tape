use std::collections::BTreeMap;
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use lofty::picture::PictureType;
use lofty::prelude::TaggedFileExt;
use lofty::read_from_path;
use tape_catalog::{CatalogEngine, CatalogError};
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
pub struct TracklistEntryViewModel {
    pub id: TrackId,
    pub title: String,
    pub artist: String,
    pub is_current: bool,
}

const TRACKLIST_PREVIEW_LEN: usize = 64;
const PREVIOUS_TRACK_THRESHOLD_MS: u64 = 2_000;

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
pub struct AppViewModel {
    pub library_query: LibraryViewQuery,
    pub selected_track_id: Option<TrackId>,
    pub tracks: Vec<TrackRowViewModel>,
    pub albums: Vec<AlbumViewModel>,
    pub album_sort_attribute: AlbumSortAttribute,
    pub album_sort_ascending: bool,
    pub selected_album_index: Option<usize>,
    pub tracklist: Vec<TracklistEntryViewModel>,
    pub player: PlayerViewModel,
    pub last_error: Option<String>,
}

impl AppViewModel {
    pub fn track_count(&self) -> usize {
        self.tracks.len()
    }

    pub fn search_query(&self) -> &str {
        &self.library_query.search_query
    }

    pub fn group_by(&self) -> LibraryGroupBy {
        self.library_query.group_by
    }

    pub fn sort_attribute(&self) -> TrackSortAttribute {
        self.library_query.sort_attribute
    }

    pub fn sort_ascending(&self) -> bool {
        self.library_query.sort_ascending
    }
}

#[derive(Clone)]
pub struct AppShell {
    inner: Arc<AppShellInner>,
}

struct AppShellInner {
    config: AppShellConfig,
    _runtime: Runtime,
    commands: mpsc::UnboundedSender<AppCommand>,
    view: watch::Receiver<AppViewModel>,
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
    ActivateTrackFromView {
        track_id: TrackId,
        view: LibraryViewQuery,
        shuffling: bool,
    },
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
    album_sort_attribute: AlbumSortAttribute,
    album_sort_ascending: bool,
    selected_album_index: Option<usize>,
    track_lookup: BTreeMap<TrackId, TrackMetadata>,
    tracklist_plan: Option<TracklistPlan>,
    tracklist_preview: Vec<TracklistEntryViewModel>,
    playback_snapshot: PlaybackSnapshot,
    artwork_path: Option<PathBuf>,
    last_error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct TrackMetadata {
    title: String,
    artist: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct TracklistPlan {
    query: LibraryViewQuery,
    group_scope: TracklistGroupScope,
    order: TracklistOrder,
    len: usize,
    cursor: usize,
    preview_start: usize,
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
enum TracklistOrder {
    Sequential { start_index: usize },
    Shuffled { anchor_track_id: TrackId, seed: u64 },
}

struct AppController {
    catalog: Arc<CatalogEngine<LibsqlStore>>,
    playback: Arc<PlaybackService<CatalogEngine<LibsqlStore>>>,
    playback_events: broadcast::Receiver<PlaybackEvent>,
    commands: mpsc::UnboundedReceiver<AppCommand>,
    view: watch::Sender<AppViewModel>,
    artwork_cache_dir: PathBuf,
    state: ProjectionState,
    last_published: AppViewModel,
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
        let (view_tx, view_rx) = watch::channel(AppViewModel::default());

        let controller = runtime.block_on(AppController::bootstrap(
            catalog.clone(),
            playback.clone(),
            playback_events,
            command_rx,
            view_tx,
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
                view: view_rx,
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
        self.inner.view.borrow().clone()
    }

    pub fn subscribe(&self) -> watch::Receiver<AppViewModel> {
        self.inner.view.clone()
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
        view: LibraryViewQuery,
        shuffling: bool,
    ) -> Result<(), AppError> {
        self.send(AppCommand::ActivateTrackFromView {
            track_id: track_id.into(),
            view,
            shuffling,
        })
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

impl AppController {
    async fn bootstrap(
        catalog: Arc<CatalogEngine<LibsqlStore>>,
        playback: Arc<PlaybackService<CatalogEngine<LibsqlStore>>>,
        playback_events: broadcast::Receiver<PlaybackEvent>,
        commands: mpsc::UnboundedReceiver<AppCommand>,
        view: watch::Sender<AppViewModel>,
        artwork_cache_dir: PathBuf,
    ) -> Result<Self, AppError> {
        let mut this = Self {
            catalog,
            playback,
            playback_events,
            commands,
            view,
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
            last_published: AppViewModel::default(),
        };

        this.refresh_playback_state().await?;
        this.refresh_library_rows().await?;
        this.refresh_album_rows().await?;
        this.publish_if_changed();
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
                    self.handle_command(command).await;
                }
                _ = playback_tick.tick() => {
                    let result = self.refresh_playback_state().await;
                    self.capture_result(result);
                }
                event = self.playback_events.recv() => {
                    match event {
                        Ok(event) => {
                            let result = self.handle_playback_event(event).await;
                            self.capture_result(result);
                        }
                        Err(broadcast::error::RecvError::Lagged(_)) => {
                            let result = self.refresh_playback_state().await;
                            self.capture_result(result);
                        }
                        Err(broadcast::error::RecvError::Closed) => break,
                    }
                }
                _ = library_tick.tick() => {
                    let result = self.refresh_library_rows().await;
                    self.capture_result(result);
                }
            }

            self.publish_if_changed();
        }
    }

    async fn handle_command(&mut self, command: AppCommand) {
        let result = match command {
            AppCommand::SetSearchQuery(query) => {
                self.state.library_query.search_query = query;
                self.state.selected_album_index = None;
                let r = self.refresh_library_rows().await;
                let r2 = self.refresh_album_rows().await;
                r.and(r2)
            }
            AppCommand::SetGroupBy(group_by) => {
                self.state.library_query.group_by = group_by;
                self.state.selected_album_index = None;
                let r = self.refresh_album_rows().await;
                let r2 = self.refresh_tracklist_preview().await;
                r.and(r2)
            }
            AppCommand::ToggleAlbumSort(attribute) => {
                if self.state.album_sort_attribute == attribute {
                    self.state.album_sort_ascending = !self.state.album_sort_ascending;
                } else {
                    self.state.album_sort_attribute = attribute;
                    self.state.album_sort_ascending = true;
                }
                self.refresh_album_rows().await
            }
            AppCommand::ViewAlbum(index) => {
                self.state.selected_album_index = Some(index);
                Ok(())
            }
            AppCommand::BackFromAlbum => {
                self.state.selected_album_index = None;
                Ok(())
            }
            AppCommand::ToggleSort(attribute) => {
                if self.state.library_query.sort_attribute == attribute {
                    self.state.library_query.sort_ascending =
                        !self.state.library_query.sort_ascending;
                } else {
                    self.state.library_query.sort_attribute = attribute;
                    self.state.library_query.sort_ascending = true;
                }
                self.refresh_library_rows().await
            }
            AppCommand::SelectTrack(track_id) => {
                self.state.selected_track_id = Some(track_id);
                Ok(())
            }
            AppCommand::ActivateTrackFromView {
                track_id,
                view,
                shuffling,
            } => {
                self.activate_track_from_view(track_id, view, shuffling)
                    .await
            }
            AppCommand::PlayTrack(track_id) => {
                self.state.selected_track_id = Some(track_id.clone());
                match self.playback.play_track(track_id).await {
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
            AppCommand::TogglePlayback => match self.toggle_playback().await {
                Ok(snapshot) => {
                    self.state.playback_snapshot = snapshot;
                    self.sync_selection_to_playback();
                    match self.refresh_artwork_path().await {
                        Ok(()) => self.refresh_tracklist_preview().await,
                        Err(error) => Err(error),
                    }
                }
                Err(error) => Err(error),
            },
            AppCommand::SnapTracklistToCurrent => self.snap_tracklist_to_current().await,
            AppCommand::ClearTracklist => {
                self.state.tracklist_plan = None;
                self.state.tracklist_preview.clear();
                Ok(())
            }
            AppCommand::Previous => self.previous_track().await,
            AppCommand::Seek(position_ms) => match self.playback.seek(position_ms).await {
                Ok(snapshot) => {
                    self.state.playback_snapshot = snapshot;
                    match self.refresh_artwork_path().await {
                        Ok(()) => self.refresh_tracklist_preview().await,
                        Err(error) => Err(error),
                    }
                }
                Err(error) => Err(AppError::from(error)),
            },
            AppCommand::Skip => match self.advance_tracklist_cursor().await {
                Ok(Some(next_track_id)) => match self.playback.play_track(next_track_id).await {
                    Ok(snapshot) => {
                        self.state.playback_snapshot = snapshot;
                        self.sync_selection_to_playback();
                        match self.refresh_artwork_path().await {
                            Ok(()) => self.refresh_tracklist_preview().await,
                            Err(error) => Err(error),
                        }
                    }
                    Err(error) => Err(AppError::from(error)),
                },
                Ok(None) => match self.playback.skip().await {
                    Ok(snapshot) => {
                        self.state.playback_snapshot = snapshot;
                        self.sync_selection_to_playback();
                        match self.refresh_artwork_path().await {
                            Ok(()) => self.refresh_tracklist_preview().await,
                            Err(error) => Err(error),
                        }
                    }
                    Err(error) => Err(AppError::from(error)),
                },
                Err(error) => Err(error),
            },
            AppCommand::RestartCurrentTrack => match self.playback.seek(0).await {
                Ok(snapshot) => {
                    self.state.playback_snapshot = snapshot;
                    match self.refresh_artwork_path().await {
                        Ok(()) => self.refresh_tracklist_preview().await,
                        Err(error) => Err(error),
                    }
                }
                Err(error) => Err(AppError::from(error)),
            },
            AppCommand::RefreshLibrary => {
                let r1 = self.refresh_library_rows().await;
                let r2 = self.refresh_album_rows().await;
                let r3 = self.refresh_tracklist_preview().await;
                r1.and(r2).and(r3)
            }
        };

        self.capture_result(result);
    }

    async fn handle_playback_event(&mut self, event: PlaybackEvent) -> Result<(), AppError> {
        match event {
            PlaybackEvent::Finished { .. } => {
                if let Some(next_track_id) = self.advance_tracklist_cursor().await? {
                    let snapshot = self.playback.play_track(next_track_id).await?;
                    self.state.playback_snapshot = snapshot;
                    self.sync_selection_to_playback();
                    self.refresh_artwork_path().await?;
                    self.refresh_tracklist_preview().await?;
                } else {
                    self.refresh_playback_state().await?;
                }
            }
            PlaybackEvent::Started { .. }
            | PlaybackEvent::Resumed { .. }
            | PlaybackEvent::Paused { .. }
            | PlaybackEvent::Seeked { .. }
            | PlaybackEvent::Skipped { .. }
            | PlaybackEvent::Stopped { .. }
            | PlaybackEvent::QueueReplaced { .. }
            | PlaybackEvent::MetricsRecorded { .. } => {
                self.refresh_playback_state().await?;
                self.refresh_tracklist_preview().await?;
            }
            PlaybackEvent::Error { message, .. } => {
                self.state.last_error = Some(message);
            }
        }

        Ok(())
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
        let Some(plan_snapshot) = self.state.tracklist_plan.clone() else {
            return Ok(());
        };

        let Some(current_track_id) = self.state.playback_snapshot.selected_track_id.as_ref() else {
            return Ok(());
        };

        let scoped_tracks = self.resolve_scoped_tracklist_tracks(&plan_snapshot).await?;
        let Some(index) =
            find_track_index_in_plan(&scoped_tracks, &plan_snapshot, current_track_id)
        else {
            return Ok(());
        };

        if let Some(plan) = &mut self.state.tracklist_plan {
            plan.preview_start = index;
        }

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
        self.state.track_lookup = build_track_lookup(&all_tracks);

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
        let Some(plan) = &self.state.tracklist_plan else {
            self.state.tracklist_preview.clear();
            return Ok(());
        };

        let scoped_tracks = self.resolve_scoped_tracklist_tracks(plan).await?;
        let current_track_id = self.state.playback_snapshot.selected_track_id.as_ref();
        let start_index = plan.preview_start.min(plan.len.saturating_sub(1));

        self.state.tracklist_preview = (start_index
            ..plan.len.min(start_index + TRACKLIST_PREVIEW_LEN))
            .filter_map(|index| {
                let track_id = track_id_at_plan_index(&scoped_tracks, plan, index)?;
                let metadata = scoped_tracks.iter().find(|track| track.id == track_id)?;
                Some(TracklistEntryViewModel {
                    id: track_id.clone(),
                    title: metadata.title.clone(),
                    artist: metadata.artist_name.clone(),
                    is_current: current_track_id.is_some_and(|current| current == &track_id),
                })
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
        view: LibraryViewQuery,
        shuffling: bool,
    ) -> Result<(), AppError> {
        let snapshot = self.playback.snapshot().await?;
        self.state.playback_snapshot = snapshot.clone();
        self.state.selected_track_id = Some(track_id.clone());

        if self.state.tracklist_plan.is_none() {
            self.state.tracklist_plan = Some(
                self.build_tracklist_plan_from_view(&track_id, &view, shuffling)
                    .await?,
            );
        } else if let Some(index) = self.find_track_index_in_tracklist(&track_id).await? {
            if let Some(plan) = &mut self.state.tracklist_plan {
                plan.cursor = index;
            }
        }

        self.state.playback_snapshot = self.playback.play_track(track_id).await?;
        self.sync_selection_to_playback();
        self.refresh_artwork_path().await?;
        self.refresh_tracklist_preview().await
    }

    async fn build_tracklist_plan_from_view(
        &mut self,
        track_id: &TrackId,
        view: &LibraryViewQuery,
        shuffling: bool,
    ) -> Result<TracklistPlan, AppError> {
        let mut tracks = self.catalog.search_tracks(&view.search_query).await?;
        sort_tracks(&mut tracks, view.sort_attribute, view.sort_ascending);
        self.state.track_lookup.extend(build_track_lookup(&tracks));

        build_tracklist_plan_from_view(&tracks, track_id, view, shuffling).ok_or_else(|| {
            AppError::new(format!(
                "track {} is not visible in the current view",
                track_id.0
            ))
        })
    }

    async fn advance_tracklist_cursor(&mut self) -> Result<Option<TrackId>, AppError> {
        let Some(plan_snapshot) = self.state.tracklist_plan.clone() else {
            return Ok(None);
        };

        let next_index =
            (plan_snapshot.cursor + 1 < plan_snapshot.len).then_some(plan_snapshot.cursor + 1);
        let Some(next_index) = next_index else {
            return Ok(None);
        };

        let track_id = self
            .track_id_at_plan_index_async(&plan_snapshot, next_index)
            .await?;
        if track_id.is_some() {
            if let Some(plan) = &mut self.state.tracklist_plan {
                plan.cursor = next_index;
            }
        }
        Ok(track_id)
    }

    async fn rewind_tracklist_cursor(&mut self) -> Result<Option<TrackId>, AppError> {
        let Some(plan_snapshot) = self.state.tracklist_plan.clone() else {
            return Ok(None);
        };

        let Some(previous_index) = plan_snapshot.cursor.checked_sub(1) else {
            return Ok(None);
        };

        let track_id = self
            .track_id_at_plan_index_async(&plan_snapshot, previous_index)
            .await?;
        if track_id.is_some() {
            if let Some(plan) = &mut self.state.tracklist_plan {
                plan.cursor = previous_index;
            }
        }
        Ok(track_id)
    }

    async fn find_track_index_in_tracklist(
        &self,
        track_id: &TrackId,
    ) -> Result<Option<usize>, AppError> {
        let Some(plan) = &self.state.tracklist_plan else {
            return Ok(None);
        };

        let scoped_tracks = self.resolve_scoped_tracklist_tracks(plan).await?;
        Ok(find_track_index_in_plan(&scoped_tracks, plan, track_id))
    }

    async fn track_id_at_plan_index_async(
        &self,
        plan: &TracklistPlan,
        index: usize,
    ) -> Result<Option<TrackId>, AppError> {
        let scoped_tracks = self.resolve_scoped_tracklist_tracks(plan).await?;
        Ok(track_id_at_plan_index(&scoped_tracks, plan, index))
    }

    async fn resolve_scoped_tracklist_tracks(
        &self,
        plan: &TracklistPlan,
    ) -> Result<Vec<Track>, AppError> {
        let mut tracks = self.catalog.search_tracks(&plan.query.search_query).await?;
        sort_tracks(
            &mut tracks,
            plan.query.sort_attribute,
            plan.query.sort_ascending,
        );
        Ok(filter_tracks_for_group_scope(&tracks, &plan.group_scope))
    }

    fn publish_if_changed(&mut self) {
        let view = self.build_view_model();
        if view != self.last_published {
            self.last_published = view.clone();
            let _ = self.view.send(view);
        }
    }

    fn build_view_model(&self) -> AppViewModel {
        let current_track_id = self.state.playback_snapshot.selected_track_id.as_ref();
        let selected_track_id = self.state.selected_track_id.as_ref();

        AppViewModel {
            library_query: self.state.library_query.clone(),
            selected_track_id: self.state.selected_track_id.clone(),
            tracks: self
                .state
                .library_rows
                .iter()
                .cloned()
                .map(|mut row| {
                    row.is_selected = selected_track_id.is_some_and(|track_id| *track_id == row.id);
                    row.is_current = current_track_id.is_some_and(|track_id| *track_id == row.id);
                    row
                })
                .collect(),
            albums: self.state.album_rows.clone(),
            album_sort_attribute: self.state.album_sort_attribute,
            album_sort_ascending: self.state.album_sort_ascending,
            selected_album_index: self.state.selected_album_index,
            tracklist: self.state.tracklist_preview.clone(),
            player: PlayerViewModel {
                track_id: self
                    .state
                    .playback_snapshot
                    .current_track
                    .as_ref()
                    .map(|track| track.track_id.clone()),
                title: self
                    .state
                    .playback_snapshot
                    .current_track
                    .as_ref()
                    .map(|track| track.title.clone())
                    .unwrap_or_default(),
                artist: self
                    .state
                    .playback_snapshot
                    .current_track
                    .as_ref()
                    .map(|track| track.artist_name.clone())
                    .unwrap_or_default(),
                status: self.state.playback_snapshot.status,
                position_ms: self.state.playback_snapshot.position_ms,
                duration_ms: self
                    .state
                    .playback_snapshot
                    .current_track
                    .as_ref()
                    .and_then(|track| track.duration_ms),
                artwork_path: self.state.artwork_path.clone(),
            },
            last_error: self.state.last_error.clone(),
        }
    }

    fn capture_result(&mut self, result: Result<(), AppError>) {
        match result {
            Ok(()) => self.state.last_error = None,
            Err(error) => self.state.last_error = Some(error.message),
        }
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

fn build_track_lookup(tracks: &[Track]) -> BTreeMap<TrackId, TrackMetadata> {
    tracks
        .iter()
        .map(|track| {
            (
                track.id.clone(),
                TrackMetadata {
                    title: track.title.clone(),
                    artist: track.artist_name.clone(),
                },
            )
        })
        .collect()
}

fn build_tracklist_plan_from_view(
    tracks: &[Track],
    selected_track_id: &TrackId,
    view: &LibraryViewQuery,
    shuffling: bool,
) -> Option<TracklistPlan> {
    let selected_track = tracks.iter().find(|track| &track.id == selected_track_id)?;
    let group_scope = group_scope_for_track(selected_track, view.group_by);
    let scoped_tracks = filter_tracks_for_group_scope(tracks, &group_scope);

    let selected_index = scoped_tracks
        .iter()
        .position(|track| track.id == *selected_track_id)?;

    if shuffling {
        let seed = rand::random::<u64>();
        return Some(TracklistPlan {
            query: view.clone(),
            group_scope,
            order: TracklistOrder::Shuffled {
                anchor_track_id: selected_track_id.clone(),
                seed,
            },
            len: scoped_tracks.len(),
            cursor: 0,
            preview_start: 0,
        });
    }

    Some(TracklistPlan {
        query: view.clone(),
        group_scope,
        order: TracklistOrder::Sequential {
            start_index: selected_index,
        },
        len: scoped_tracks.len().saturating_sub(selected_index),
        cursor: 0,
        preview_start: 0,
    })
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

fn find_track_index_in_plan(
    scoped_tracks: &[Track],
    plan: &TracklistPlan,
    track_id: &TrackId,
) -> Option<usize> {
    match &plan.order {
        TracklistOrder::Sequential { start_index } => scoped_tracks
            .iter()
            .position(|track| &track.id == track_id)
            .filter(|index| *index >= *start_index)
            .map(|index| index - start_index),
        TracklistOrder::Shuffled {
            anchor_track_id,
            seed,
        } => {
            if track_id == anchor_track_id {
                return Some(0);
            }

            let rest = scoped_tracks
                .iter()
                .filter(|track| track.id != *anchor_track_id)
                .map(|track| track.id.clone())
                .collect::<Vec<_>>();
            let target = rest.iter().position(|candidate| candidate == track_id)?;
            let permutation = FeistelPermutation::new(rest.len(), *seed);
            (0..rest.len())
                .find(|index| permutation.permute(*index) == target)
                .map(|index| index + 1)
        }
    }
}

fn track_id_at_plan_index(
    scoped_tracks: &[Track],
    plan: &TracklistPlan,
    index: usize,
) -> Option<TrackId> {
    if index >= plan.len {
        return None;
    }

    match &plan.order {
        TracklistOrder::Sequential { start_index } => scoped_tracks
            .get(start_index + index)
            .map(|track| track.id.clone()),
        TracklistOrder::Shuffled {
            anchor_track_id,
            seed,
        } => {
            if index == 0 {
                return Some(anchor_track_id.clone());
            }

            let rest = scoped_tracks
                .iter()
                .filter(|track| track.id != *anchor_track_id)
                .collect::<Vec<_>>();
            let permutation = FeistelPermutation::new(rest.len(), *seed);
            let rest_index = permutation.permute(index - 1);
            rest.get(rest_index).map(|track| track.id.clone())
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct FeistelPermutation {
    len: usize,
    seed: u64,
    bits: u32,
}

impl FeistelPermutation {
    fn new(len: usize, seed: u64) -> Self {
        let bits = next_power_of_four_bits(len.max(1) as u64);
        Self { len, seed, bits }
    }

    fn permute(&self, index: usize) -> usize {
        if self.len <= 1 {
            return 0;
        }

        let domain_len = 1_u64 << self.bits;
        let half_bits = self.bits / 2;
        let half_mask = (1_u64 << half_bits) - 1;
        let mut value = index as u64;

        loop {
            let mut left = value >> half_bits;
            let mut right = value & half_mask;

            for round in 0..4_u64 {
                let f = feistel_round(right, self.seed, round) & half_mask;
                let next_left = right;
                let next_right = left ^ f;
                left = next_left;
                right = next_right;
            }

            let candidate = ((left << half_bits) | right) % domain_len;
            if candidate < self.len as u64 {
                return candidate as usize;
            }
            value = candidate;
        }
    }
}

fn next_power_of_four_bits(len: u64) -> u32 {
    let mut bits = 0;
    let mut domain = 1_u64;
    while domain < len {
        domain <<= 2;
        bits += 2;
    }
    bits.max(2)
}

fn feistel_round(value: u64, seed: u64, round: u64) -> u64 {
    let mixed = value
        ^ seed.rotate_left((round as u32) * 7)
        ^ (0x9E37_79B9_7F4A_7C15_u64.wrapping_mul(round + 1));
    let mixed = mixed ^ (mixed >> 30);
    let mixed = mixed.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    let mixed = mixed ^ (mixed >> 27);
    let mixed = mixed.wrapping_mul(0x94D0_49BB_1331_11EB);
    mixed ^ (mixed >> 31)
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
    fn non_shuffle_track_view_keeps_tracks_below_selection() {
        let tracks = vec![
            test_track("a", "A", "artist-1", "Artist 1", None, None),
            test_track("b", "B", "artist-1", "Artist 1", None, None),
            test_track("c", "C", "artist-2", "Artist 2", None, None),
        ];

        let plan = build_tracklist_plan_from_view(
            &tracks,
            &TrackId::from("b"),
            &LibraryViewQuery {
                group_by: LibraryGroupBy::Track,
                ..LibraryViewQuery::default()
            },
            false,
        )
        .unwrap();

        assert_eq!(plan.len, 2);
        assert_eq!(
            track_id_at_plan_index(&tracks, &plan, 0),
            Some(TrackId::from("b"))
        );
        assert_eq!(
            track_id_at_plan_index(&tracks, &plan, 1),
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

        let plan = build_tracklist_plan_from_view(
            &tracks,
            &TrackId::from("a1"),
            &LibraryViewQuery {
                group_by: LibraryGroupBy::Album,
                ..LibraryViewQuery::default()
            },
            false,
        )
        .unwrap();

        let scoped = filter_tracks_for_group_scope(&tracks, &plan.group_scope);
        assert_eq!(plan.len, 2);
        assert_eq!(
            track_id_at_plan_index(&scoped, &plan, 0),
            Some(TrackId::from("a1"))
        );
        assert_eq!(
            track_id_at_plan_index(&scoped, &plan, 1),
            Some(TrackId::from("a2"))
        );
    }

    #[test]
    fn shuffle_keeps_clicked_track_first() {
        let tracks = vec![
            test_track("a", "A", "artist-1", "Artist 1", None, None),
            test_track("b", "B", "artist-1", "Artist 1", None, None),
            test_track("c", "C", "artist-1", "Artist 1", None, None),
        ];

        let plan = build_tracklist_plan_from_view(
            &tracks,
            &TrackId::from("b"),
            &LibraryViewQuery {
                group_by: LibraryGroupBy::Track,
                ..LibraryViewQuery::default()
            },
            true,
        )
        .unwrap();

        assert_eq!(plan.len, 3);
        assert_eq!(
            track_id_at_plan_index(&tracks, &plan, 0),
            Some(TrackId::from("b"))
        );
        let ids = (0..plan.len)
            .filter_map(|index| track_id_at_plan_index(&tracks, &plan, index))
            .collect::<Vec<_>>();
        assert_eq!(ids.len(), 3);
        assert!(ids.contains(&TrackId::from("a")));
        assert!(ids.contains(&TrackId::from("b")));
        assert!(ids.contains(&TrackId::from("c")));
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

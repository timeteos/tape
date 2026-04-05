use std::collections::BTreeMap;
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use rand::seq::SliceRandom;
use tape_catalog::{CatalogEngine, CatalogError};
use tape_core::{DeviceId, Track, TrackId, TrackSource};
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
    pub availability: TrackAvailability,
    pub is_selected: bool,
    pub is_current: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TracklistEntryViewModel {
    pub id: TrackId,
    pub title: String,
    pub artist: String,
    pub is_current: bool,
}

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
    SelectTrack(TrackId),
    ActivateTrackFromView {
        track_id: TrackId,
        view: LibraryViewQuery,
        shuffling: bool,
    },
    PlayTrack(TrackId),
    TogglePlayback,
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
    track_lookup: BTreeMap<TrackId, TrackMetadata>,
    tracklist: Vec<TrackId>,
    tracklist_cursor: Option<usize>,
    playback_snapshot: PlaybackSnapshot,
    artwork_path: Option<PathBuf>,
    last_error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct TrackMetadata {
    title: String,
    artist: String,
}

struct AppController {
    catalog: Arc<CatalogEngine<LibsqlStore>>,
    playback: Arc<PlaybackService<CatalogEngine<LibsqlStore>>>,
    playback_events: broadcast::Receiver<PlaybackEvent>,
    commands: mpsc::UnboundedReceiver<AppCommand>,
    view: watch::Sender<AppViewModel>,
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
    ) -> Result<Self, AppError> {
        let mut this = Self {
            catalog,
            playback,
            playback_events,
            commands,
            view,
            state: ProjectionState {
                library_query: LibraryViewQuery {
                    sort_attribute: TrackSortAttribute::Artist,
                    sort_ascending: true,
                    ..LibraryViewQuery::default()
                },
                ..ProjectionState::default()
            },
            last_published: AppViewModel::default(),
        };

        this.refresh_playback_state().await?;
        this.refresh_library_rows().await?;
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
                self.refresh_library_rows().await
            }
            AppCommand::SetGroupBy(group_by) => {
                self.state.library_query.group_by = group_by;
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
                        self.refresh_artwork_path().await
                    }
                    Err(error) => Err(AppError::from(error)),
                }
            }
            AppCommand::TogglePlayback => match self.toggle_playback().await {
                Ok(snapshot) => {
                    self.state.playback_snapshot = snapshot;
                    self.sync_selection_to_playback();
                    self.refresh_artwork_path().await
                }
                Err(error) => Err(error),
            },
            AppCommand::Seek(position_ms) => match self.playback.seek(position_ms).await {
                Ok(snapshot) => {
                    self.state.playback_snapshot = snapshot;
                    self.refresh_artwork_path().await
                }
                Err(error) => Err(AppError::from(error)),
            },
            AppCommand::Skip => {
                if let Some(next_track_id) = self.advance_tracklist_cursor() {
                    match self.playback.play_track(next_track_id).await {
                        Ok(snapshot) => {
                            self.state.playback_snapshot = snapshot;
                            self.sync_selection_to_playback();
                            self.refresh_artwork_path().await
                        }
                        Err(error) => Err(AppError::from(error)),
                    }
                } else {
                    match self.playback.skip().await {
                        Ok(snapshot) => {
                            self.state.playback_snapshot = snapshot;
                            self.sync_selection_to_playback();
                            self.refresh_artwork_path().await
                        }
                        Err(error) => Err(AppError::from(error)),
                    }
                }
            }
            AppCommand::RestartCurrentTrack => match self.playback.seek(0).await {
                Ok(snapshot) => {
                    self.state.playback_snapshot = snapshot;
                    self.refresh_artwork_path().await
                }
                Err(error) => Err(AppError::from(error)),
            },
            AppCommand::RefreshLibrary => self.refresh_library_rows().await,
        };

        self.capture_result(result);
    }

    async fn handle_playback_event(&mut self, event: PlaybackEvent) -> Result<(), AppError> {
        match event {
            PlaybackEvent::Finished { .. } => {
                if let Some(next_track_id) = self.advance_tracklist_cursor() {
                    let snapshot = self.playback.play_track(next_track_id).await?;
                    self.state.playback_snapshot = snapshot;
                    self.sync_selection_to_playback();
                    self.refresh_artwork_path().await?;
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
            }
            PlaybackEvent::Error { message, .. } => {
                self.state.last_error = Some(message);
            }
        }

        Ok(())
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

        let Some(blob_id) = track.cover_art else {
            self.state.artwork_path = None;
            return Ok(());
        };

        self.state.artwork_path = self
            .catalog
            .store()
            .read_blob_entry(&blob_id)
            .await?
            .and_then(|entry| entry.local_path);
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

        if self.state.tracklist.is_empty() {
            let next_tracklist = self
                .build_tracklist_from_view(&track_id, &view, shuffling)
                .await?;
            self.state.tracklist_cursor = (!next_tracklist.is_empty()).then_some(0);
            self.state.tracklist = next_tracklist;
        }

        self.state.playback_snapshot = self.playback.play_track(track_id).await?;
        self.sync_selection_to_playback();
        self.refresh_artwork_path().await
    }

    async fn build_tracklist_from_view(
        &mut self,
        track_id: &TrackId,
        view: &LibraryViewQuery,
        shuffling: bool,
    ) -> Result<Vec<TrackId>, AppError> {
        let mut tracks = self.catalog.search_tracks(&view.search_query).await?;
        sort_tracks(&mut tracks, view.sort_attribute, view.sort_ascending);
        self.state.track_lookup.extend(build_track_lookup(&tracks));

        materialize_tracklist_from_view(&tracks, track_id, view.group_by, shuffling).ok_or_else(
            || {
                AppError::new(format!(
                    "track {} is not visible in the current view",
                    track_id.0
                ))
            },
        )
    }

    fn advance_tracklist_cursor(&mut self) -> Option<TrackId> {
        let next_index = self
            .state
            .tracklist_cursor
            .and_then(|current| (current + 1 < self.state.tracklist.len()).then_some(current + 1));

        self.state.tracklist_cursor = next_index;
        next_index.and_then(|index| self.state.tracklist.get(index).cloned())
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
            tracklist: self
                .state
                .tracklist
                .iter()
                .filter_map(|track_id| {
                    let metadata = self.state.track_lookup.get(track_id)?;
                    Some(TracklistEntryViewModel {
                        id: track_id.clone(),
                        title: metadata.title.clone(),
                        artist: metadata.artist.clone(),
                        is_current: current_track_id
                            .is_some_and(|current_track_id| current_track_id == track_id),
                    })
                })
                .collect(),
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

fn materialize_tracklist_from_view(
    tracks: &[Track],
    selected_track_id: &TrackId,
    group_by: LibraryGroupBy,
    shuffling: bool,
) -> Option<Vec<TrackId>> {
    let selected_track = tracks.iter().find(|track| &track.id == selected_track_id)?;
    let scoped_tracks = tracks
        .iter()
        .filter(|track| same_group(track, selected_track, group_by))
        .collect::<Vec<_>>();

    let selected_index = scoped_tracks
        .iter()
        .position(|track| track.id == *selected_track_id)?;

    if shuffling {
        let mut queue = scoped_tracks
            .into_iter()
            .map(|track| track.id.clone())
            .collect::<Vec<_>>();
        let mut rng = rand::rng();
        if let Some(first_index) = queue
            .iter()
            .position(|track_id| track_id == selected_track_id)
        {
            let first = queue.remove(first_index);
            queue.shuffle(&mut rng);
            queue.insert(0, first);
        }
        return Some(queue);
    }

    Some(
        scoped_tracks
            .into_iter()
            .skip(selected_index)
            .map(|track| track.id.clone())
            .collect(),
    )
}

fn same_group(left: &Track, right: &Track, group_by: LibraryGroupBy) -> bool {
    match group_by {
        LibraryGroupBy::Track => true,
        LibraryGroupBy::Album => match (&left.album_id, &right.album_id) {
            (Some(left_album_id), Some(right_album_id)) => left_album_id == right_album_id,
            _ => normalized_optional(&left.album_title) == normalized_optional(&right.album_title),
        },
        LibraryGroupBy::Artist => left.artist_id == right.artist_id,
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

#[cfg(test)]
mod tests {
    use super::*;
    use tape_core::{ArtistId, BlobId, TrackSource};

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

        let queue = materialize_tracklist_from_view(
            &tracks,
            &TrackId::from("b"),
            LibraryGroupBy::Track,
            false,
        )
        .unwrap();

        assert_eq!(queue, vec![TrackId::from("b"), TrackId::from("c")]);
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

        let queue = materialize_tracklist_from_view(
            &tracks,
            &TrackId::from("a1"),
            LibraryGroupBy::Album,
            false,
        )
        .unwrap();

        assert_eq!(queue, vec![TrackId::from("a1"), TrackId::from("a2")]);
    }

    #[test]
    fn shuffle_keeps_clicked_track_first() {
        let tracks = vec![
            test_track("a", "A", "artist-1", "Artist 1", None, None),
            test_track("b", "B", "artist-1", "Artist 1", None, None),
            test_track("c", "C", "artist-1", "Artist 1", None, None),
        ];

        let queue = materialize_tracklist_from_view(
            &tracks,
            &TrackId::from("b"),
            LibraryGroupBy::Track,
            true,
        )
        .unwrap();

        assert_eq!(queue.first(), Some(&TrackId::from("b")));
        assert_eq!(queue.len(), 3);
    }
}

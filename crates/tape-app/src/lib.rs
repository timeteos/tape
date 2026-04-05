use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use tape_catalog::{CatalogEngine, CatalogError};
use tape_core::{DeviceId, Track, TrackId, TrackSource};
use tape_playback::{PlaybackError, PlaybackService, PlaybackSnapshot, PlaybackStatus};
use tape_store::{BlobCacheStatus, BlobStore, LibsqlStore, LibsqlStoreConfig, StoreError};
use tokio::runtime::{Builder, Runtime};
use tokio::sync::{mpsc, watch};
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
    pub search_query: String,
    pub group_by: LibraryGroupBy,
    pub sort_attribute: TrackSortAttribute,
    pub sort_ascending: bool,
    pub selected_track_id: Option<TrackId>,
    pub tracks: Vec<TrackRowViewModel>,
    pub player: PlayerViewModel,
    pub last_error: Option<String>,
}

impl AppViewModel {
    pub fn track_count(&self) -> usize {
        self.tracks.len()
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
    PlayTrack(TrackId),
    TogglePlayback,
    Seek(u64),
    Skip,
    RestartCurrentTrack,
    RefreshLibrary,
}

#[derive(Debug, Default)]
struct ProjectionState {
    search_query: String,
    group_by: LibraryGroupBy,
    sort_attribute: TrackSortAttribute,
    sort_ascending: bool,
    selected_track_id: Option<TrackId>,
    library_rows: Vec<TrackRowViewModel>,
    playback_snapshot: PlaybackSnapshot,
    artwork_path: Option<PathBuf>,
    last_error: Option<String>,
}

struct AppController {
    catalog: Arc<CatalogEngine<LibsqlStore>>,
    playback: Arc<PlaybackService<CatalogEngine<LibsqlStore>>>,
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

        let (commands, command_rx) = mpsc::unbounded_channel();
        let (view_tx, view_rx) = watch::channel(AppViewModel::default());

        let controller = runtime.block_on(AppController::bootstrap(
            catalog.clone(),
            playback.clone(),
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
        commands: mpsc::UnboundedReceiver<AppCommand>,
        view: watch::Sender<AppViewModel>,
    ) -> Result<Self, AppError> {
        let mut this = Self {
            catalog,
            playback,
            commands,
            view,
            state: ProjectionState {
                sort_attribute: TrackSortAttribute::Artist,
                sort_ascending: true,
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
        let mut playback_tick = tokio::time::interval(Duration::from_millis(250));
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
                self.state.search_query = query;
                self.refresh_library_rows().await
            }
            AppCommand::SetGroupBy(group_by) => {
                self.state.group_by = group_by;
                Ok(())
            }
            AppCommand::ToggleSort(attribute) => {
                if self.state.sort_attribute == attribute {
                    self.state.sort_ascending = !self.state.sort_ascending;
                } else {
                    self.state.sort_attribute = attribute;
                    self.state.sort_ascending = true;
                }
                self.refresh_library_rows().await
            }
            AppCommand::SelectTrack(track_id) => {
                self.state.selected_track_id = Some(track_id);
                Ok(())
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
            AppCommand::Skip => match self.playback.skip().await {
                Ok(snapshot) => {
                    self.state.playback_snapshot = snapshot;
                    self.sync_selection_to_playback();
                    self.refresh_artwork_path().await
                }
                Err(error) => Err(AppError::from(error)),
            },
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
        let mut tracks = self.catalog.search_tracks(&self.state.search_query).await?;
        sort_tracks(
            &mut tracks,
            self.state.sort_attribute,
            self.state.sort_ascending,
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
            search_query: self.state.search_query.clone(),
            group_by: self.state.group_by,
            sort_attribute: self.state.sort_attribute,
            sort_ascending: self.state.sort_ascending,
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

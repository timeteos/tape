use std::path::{Path, PathBuf};
use std::sync::Arc;

use tape_catalog::CatalogEngine;
use tape_core::tracklist::TrackListPosition;
use tape_core::{DeviceId, TrackId};
use tape_playback::{PlaybackEvent, PlaybackService};
use tape_store::{LibsqlStore, LibsqlStoreConfig};
use tokio::runtime::{Builder, Runtime};
use tokio::sync::{broadcast, mpsc, watch};

use crate::controller::{AppController, artwork_cache_dir_for_db};
use crate::{
    AlbumSortAttribute, AppError, AppViewModel, LibraryGroupBy, LibraryViewModel, PlayerViewModel,
    SearchBarViewModel, StatusViewModel, TagsViewModel, TrackSortAttribute, TracklistViewModel,
};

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

#[derive(Clone)]
pub struct AppShell {
    pub(crate) inner: Arc<AppShellInner>,
}

pub(crate) struct AppShellInner {
    pub(crate) config: AppShellConfig,
    pub(crate) _runtime: Runtime,
    pub(crate) commands: mpsc::UnboundedSender<AppCommand>,
    pub(crate) player_view: watch::Receiver<Option<PlayerViewModel>>,
    pub(crate) library_view: watch::Receiver<LibraryViewModel>,
    pub(crate) tracklist_view: watch::Receiver<TracklistViewModel>,
    pub(crate) search_view: watch::Receiver<SearchBarViewModel>,
    pub(crate) tags_view: watch::Receiver<TagsViewModel>,
    pub(crate) status_view: watch::Receiver<StatusViewModel>,
}

#[derive(Debug)]
pub(crate) enum AppCommand {
    SetSearchQuery(String),
    SetGroupBy(LibraryGroupBy),
    ToggleSort(TrackSortAttribute),
    ToggleAlbumSort(AlbumSortAttribute),
    ViewAlbum(usize),
    BackFromAlbum,
    ViewArtist(usize),
    BackFromArtist,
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
        let playback_events: broadcast::Receiver<PlaybackEvent> = playback.subscribe_events();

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

    pub fn view_artist(&self, index: usize) -> Result<(), AppError> {
        self.send(AppCommand::ViewArtist(index))
    }

    pub fn back_from_artist(&self) -> Result<(), AppError> {
        self.send(AppCommand::BackFromArtist)
    }

    fn send(&self, command: AppCommand) -> Result<(), AppError> {
        self.inner
            .commands
            .send(command)
            .map_err(|_| AppError::new("application controller is no longer running"))
    }
}

use std::path::{Path, PathBuf};
use std::sync::Arc;

use tape_catalog::{Catalog, CatalogConfig, CatalogService};
use tape_core::tracklist::TrackListPosition;
use tape_core::{AlbumId, ArtistId, DeviceId, NodeId, TagId, TrackId};
use tape_playback::{AudioBackend, PlaybackEngine, PlaybackEvent, PlaybackService};
use tape_replication::{
    BlobTransferService, ConnectionService, ReplicationService, RustBlobTransferService,
    RustConnectionService, RustMetadataSyncService,
};
use tape_storage::{NativeTapeStorage, TapeStorage, TapeStorageConfig};
use tokio::runtime::{Builder, Runtime};
use tokio::sync::{broadcast, mpsc, watch};

use crate::api::{AppCommand, AppSubscriptions};
use crate::controllers::AppController;
use crate::{
    AlbumSortAttribute, AppError, AppViewModel, LibraryGroupBy, LibraryInfoViewModel,
    LibraryViewModel, PlayerViewModel, ReplicationViewModel, SearchBarViewModel, StartupState,
    StatusViewModel, TagsViewModel, TrackSortAttribute, TracklistViewModel,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TapeAppConfig {
    pub device_id: DeviceId,
    pub device_name: String,
    pub registry_db_path: PathBuf,
    pub db_path: PathBuf,
    pub library_name: String,
    pub files_path: PathBuf,
    pub artwork_cache_dir: PathBuf,
    pub database_staging_dir: Option<PathBuf>,
}

impl TapeAppConfig {
    pub fn new(device_id: impl Into<DeviceId>, db_path: impl Into<PathBuf>) -> Self {
        let db_path = db_path.into();
        let registry_db_path = default_registry_db_path_for_db(&db_path);
        let files_path = default_files_path_for_db(&db_path);
        let artwork_cache_dir = default_artwork_cache_dir_for_db(&db_path);
        Self {
            device_id: device_id.into(),
            device_name: default_device_name(),
            registry_db_path,
            db_path,
            library_name: "Tape Library".to_owned(),
            files_path,
            artwork_cache_dir,
            database_staging_dir: None,
        }
    }

    pub fn with_artwork_cache_dir(mut self, artwork_cache_dir: impl Into<PathBuf>) -> Self {
        self.artwork_cache_dir = artwork_cache_dir.into();
        self
    }

    pub fn with_database_staging_dir(mut self, staging_dir: impl Into<PathBuf>) -> Self {
        self.database_staging_dir = Some(staging_dir.into());
        self
    }
}

#[derive(Clone)]
pub struct TapeApp {
    pub(crate) inner: Arc<TapeAppInner>,
}

pub(crate) struct TapeAppInner {
    pub(crate) config: TapeAppConfig,
    pub(crate) _runtime: Runtime,
    pub(crate) commands: mpsc::UnboundedSender<AppCommand>,
    pub(crate) player_view: watch::Receiver<Option<PlayerViewModel>>,
    pub(crate) library_view: watch::Receiver<LibraryViewModel>,
    pub(crate) tracklist_view: watch::Receiver<TracklistViewModel>,
    pub(crate) search_view: watch::Receiver<SearchBarViewModel>,
    pub(crate) tags_view: watch::Receiver<TagsViewModel>,
    pub(crate) status_view: watch::Receiver<StatusViewModel>,
    pub(crate) replication_view: watch::Receiver<ReplicationViewModel>,
    pub(crate) library_info_view: watch::Receiver<LibraryInfoViewModel>,
    pub(crate) startup_empty: bool,
}

impl TapeApp {
    pub fn open(config: TapeAppConfig) -> Result<Self, AppError> {
        Self::open_with_audio_backend(config, tape_playback::RodioAudioBackend::new()?)
    }

    pub fn open_with_audio_backend(
        config: TapeAppConfig,
        audio_backend: impl AudioBackend + 'static,
    ) -> Result<Self, AppError> {
        let runtime = Builder::new_multi_thread()
            .enable_all()
            .build()
            .map_err(|error| AppError::new(format!("failed to build tokio runtime: {error}")))?;

        let mut config = config;
        let native_storage = match runtime.block_on(NativeTapeStorage::open(TapeStorageConfig {
            registry_db_path: config.registry_db_path.clone(),
            initial_library_label: config.library_name.clone(),
            initial_catalog_db_path: config.db_path.clone(),
            blob_root: config.files_path.clone(),
            artwork_cache_dir: config.artwork_cache_dir.clone(),
            database_staging_dir: config.database_staging_dir.clone(),
        })) {
            Ok(storage) => storage,
            Err(error) => return Ok(Self::unavailable(config, runtime, error.to_string())),
        };
        let Some(active_library) = native_storage.library() else {
            return Ok(Self::empty(config, runtime, native_storage));
        };
        config.db_path = active_library.db_path;
        config.library_name = active_library.label;
        config.files_path = native_storage.blob_root();
        config.artwork_cache_dir = native_storage.artwork_cache_dir();
        let storage: Arc<dyn TapeStorage> = Arc::new(native_storage);

        let catalog = match runtime.block_on(Catalog::open(CatalogConfig {
            db_path: config.db_path.clone(),
            device_id: config.device_id.clone(),
            node_id: NodeId::from(config.device_id.0.clone()),
            device_name: config.device_name.clone(),
            library_name: config.library_name.clone(),
        })) {
            Ok(catalog) => Arc::new(catalog),
            Err(error) => return Ok(Self::unavailable(config, runtime, error.to_string())),
        };
        let playback: Arc<dyn PlaybackService> =
            Arc::new(PlaybackEngine::with_backend(catalog.clone(), audio_backend));
        let connection: Arc<dyn ConnectionService> =
            Arc::new(RustConnectionService::with_identity(
                config.device_id.0.clone(),
                config.device_id.clone(),
                config.device_name.clone(),
            )?);
        let replication = connection.replication_manager();
        let replication_server =
            match runtime.block_on(replication.start_replication_server(catalog.clone())) {
                Ok(server) => server,
                Err(error) => return Ok(Self::unavailable(config, runtime, error.message)),
            };
        let sync_engine = Arc::new(RustMetadataSyncService::new(
            catalog.clone(),
            connection.clone(),
        ));
        let blob_transfer: Arc<dyn BlobTransferService> = Arc::new(RustBlobTransferService::new(
            catalog.clone(),
            replication.clone(),
            storage.clone(),
            connection.clone(),
        ));
        let playback_events: broadcast::Receiver<PlaybackEvent> = playback.subscribe();
        let app_catalog: Arc<dyn CatalogService> = catalog.clone();
        let replication_service: Arc<dyn ReplicationService> = replication.clone();

        let (commands, command_rx) = mpsc::unbounded_channel();
        let (player_view_tx, player_view_rx) = watch::channel(None);
        let (library_view_tx, library_view_rx) = watch::channel(LibraryViewModel::default());
        let (tracklist_view_tx, tracklist_view_rx) = watch::channel(TracklistViewModel::default());
        let (search_view_tx, search_view_rx) = watch::channel(SearchBarViewModel::default());
        let (tags_view_tx, tags_view_rx) = watch::channel(TagsViewModel::default());
        let (status_view_tx, status_view_rx) = watch::channel(StatusViewModel::default());
        let (replication_view_tx, replication_view_rx) =
            watch::channel(ReplicationViewModel::default());
        let (library_info_view_tx, library_info_view_rx) =
            watch::channel(LibraryInfoViewModel::default());

        let controller = match runtime.block_on(AppController::bootstrap(
            app_catalog,
            catalog.clone(),
            playback.clone(),
            blob_transfer,
            connection,
            sync_engine,
            replication_service,
            replication_server,
            storage,
            playback_events,
            command_rx,
            player_view_tx,
            library_view_tx,
            tracklist_view_tx,
            search_view_tx,
            tags_view_tx,
            status_view_tx,
            replication_view_tx,
            library_info_view_tx,
            config.library_name.clone(),
        )) {
            Ok(controller) => controller,
            Err(error) => return Ok(Self::unavailable(config, runtime, error.message)),
        };

        runtime.spawn(async move {
            controller.run().await;
        });

        Ok(Self {
            inner: Arc::new(TapeAppInner {
                config,
                _runtime: runtime,
                commands,
                player_view: player_view_rx,
                library_view: library_view_rx,
                tracklist_view: tracklist_view_rx,
                search_view: search_view_rx,
                tags_view: tags_view_rx,
                status_view: status_view_rx,
                replication_view: replication_view_rx,
                library_info_view: library_info_view_rx,
                startup_empty: false,
            }),
        })
    }

    fn empty(config: TapeAppConfig, runtime: Runtime, native_storage: NativeTapeStorage) -> Self {
        let (commands, _command_rx) = mpsc::unbounded_channel();
        let (_, player_view_rx) = watch::channel(None);
        let (_, library_view_rx) = watch::channel(LibraryViewModel::default());
        let (_, tracklist_view_rx) = watch::channel(TracklistViewModel::default());
        let (_, search_view_rx) = watch::channel(SearchBarViewModel::default());
        let (_, tags_view_rx) = watch::channel(TagsViewModel::default());
        let (_, status_view_rx) = watch::channel(StatusViewModel::default());
        let (_, replication_view_rx) = watch::channel(ReplicationViewModel::default());
        let (_, library_info_view_rx) = watch::channel(LibraryInfoViewModel {
            library_name: config.library_name.clone(),
            database_path: config.db_path.clone(),
            files_path: native_storage.blob_root(),
            ..LibraryInfoViewModel::default()
        });

        Self {
            inner: Arc::new(TapeAppInner {
                config,
                _runtime: runtime,
                commands,
                player_view: player_view_rx,
                library_view: library_view_rx,
                tracklist_view: tracklist_view_rx,
                search_view: search_view_rx,
                tags_view: tags_view_rx,
                status_view: status_view_rx,
                replication_view: replication_view_rx,
                library_info_view: library_info_view_rx,
                startup_empty: true,
            }),
        }
    }

    fn unavailable(config: TapeAppConfig, runtime: Runtime, message: String) -> Self {
        let (commands, _command_rx) = mpsc::unbounded_channel();
        let (_, player_view_rx) = watch::channel(None);
        let (_, library_view_rx) = watch::channel(LibraryViewModel::default());
        let (_, tracklist_view_rx) = watch::channel(TracklistViewModel::default());
        let (_, search_view_rx) = watch::channel(SearchBarViewModel::default());
        let (_, tags_view_rx) = watch::channel(TagsViewModel::default());
        let (_, status_view_rx) = watch::channel(StatusViewModel {
            last_error: Some(format!(
                "{}\n\nDatabase: {}",
                message,
                config.db_path.display()
            )),
        });
        let (_, replication_view_rx) = watch::channel(ReplicationViewModel::default());
        let (_, library_info_view_rx) = watch::channel(LibraryInfoViewModel {
            library_name: config.library_name.clone(),
            database_path: config.db_path.clone(),
            files_path: config.files_path.clone(),
            last_error: Some(format!(
                "{}\n\nDatabase: {}",
                message,
                config.db_path.display()
            )),
            ..LibraryInfoViewModel::default()
        });

        Self {
            inner: Arc::new(TapeAppInner {
                config,
                _runtime: runtime,
                commands,
                player_view: player_view_rx,
                library_view: library_view_rx,
                tracklist_view: tracklist_view_rx,
                search_view: search_view_rx,
                tags_view: tags_view_rx,
                status_view: status_view_rx,
                replication_view: replication_view_rx,
                library_info_view: library_info_view_rx,
                startup_empty: true,
            }),
        }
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

    pub fn files_path(&self) -> &Path {
        &self.inner.config.files_path
    }

    pub fn view(&self) -> StartupState {
        if self.inner.startup_empty {
            return StartupState::Empty;
        }

        let mut library_info = self.library_info_view();
        let replication = self.replication_view();
        library_info.last_error = self
            .status_view()
            .last_error
            .or_else(|| replication.last_error.clone());
        library_info.replication = replication;

        StartupState::Full(AppViewModel {
            player: self.player_view(),
            library: self.library_view(),
            tracklist: self.tracklist_view(),
            search: self.search_view(),
            tags: self.tags_view(),
            library_info,
        })
    }

    pub fn player_view(&self) -> Option<PlayerViewModel> {
        self.inner.player_view.borrow().clone()
    }

    pub fn subscribe_player(&self) -> watch::Receiver<Option<PlayerViewModel>> {
        self.inner.player_view.clone()
    }

    pub fn subscriptions(&self) -> AppSubscriptions {
        AppSubscriptions {
            player: self.subscribe_player(),
            library: self.subscribe_library(),
            tracklist: self.subscribe_tracklist(),
            search: self.subscribe_search(),
            tags: self.subscribe_tags(),
            status: self.subscribe_status(),
            replication: self.subscribe_replication(),
            library_info: self.subscribe_library_info(),
        }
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

    pub fn replication_view(&self) -> ReplicationViewModel {
        self.inner.replication_view.borrow().clone()
    }

    pub fn subscribe_replication(&self) -> watch::Receiver<ReplicationViewModel> {
        self.inner.replication_view.clone()
    }

    pub fn library_info_view(&self) -> LibraryInfoViewModel {
        self.inner.library_info_view.borrow().clone()
    }

    pub fn subscribe_library_info(&self) -> watch::Receiver<LibraryInfoViewModel> {
        self.inner.library_info_view.clone()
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

    pub fn set_library_track_visible_range(
        &self,
        start: usize,
        end: usize,
    ) -> Result<(), AppError> {
        self.send(AppCommand::SetLibraryTrackVisibleRange { start, end })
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

    pub fn import_path(&self, path: std::path::PathBuf) -> Result<(), AppError> {
        self.send(AppCommand::ImportPath(path))
    }

    pub fn refresh_library(&self) -> Result<(), AppError> {
        self.send(AppCommand::RefreshLibrary)
    }

    pub fn start_library_discovery(&self) -> Result<(), AppError> {
        self.send(AppCommand::StartLibraryDiscovery)
    }

    pub fn stop_library_discovery(&self) -> Result<(), AppError> {
        self.send(AppCommand::StopLibraryDiscovery)
    }

    pub fn submit_pairing_code(&self, code: impl Into<String>) -> Result<(), AppError> {
        self.send(AppCommand::SubmitPairingCode(code.into()))
    }

    pub fn start_pairing_server(&self) -> Result<(), AppError> {
        self.send(AppCommand::StartPairingServer)
    }

    pub fn cancel_pairing_server(&self) -> Result<(), AppError> {
        self.send(AppCommand::CancelPairingServer)
    }

    pub fn sync_library(&self) -> Result<(), AppError> {
        self.send(AppCommand::SyncLibrary)
    }

    pub fn download_track(&self, track_id: impl Into<TrackId>) -> Result<(), AppError> {
        self.send(AppCommand::DownloadTrack {
            track_id: track_id.into(),
        })
    }

    pub fn download_tracks(&self, track_ids: Vec<TrackId>) -> Result<(), AppError> {
        self.send(AppCommand::DownloadTracks { track_ids })
    }

    pub fn toggle_track_tag(
        &self,
        track_id: impl Into<TrackId>,
        tag_id: impl Into<TagId>,
    ) -> Result<(), AppError> {
        self.send(AppCommand::ToggleTrackTag {
            track_id: track_id.into(),
            tag_id: tag_id.into(),
        })
    }

    pub fn create_tag(&self, name: impl Into<String>) -> Result<(), AppError> {
        self.send(AppCommand::CreateTag {
            name: name.into(),
            track_id: None,
        })
    }

    pub fn create_tag_for_track(
        &self,
        name: impl Into<String>,
        track_id: impl Into<TrackId>,
    ) -> Result<(), AppError> {
        self.send(AppCommand::CreateTag {
            name: name.into(),
            track_id: Some(track_id.into()),
        })
    }

    pub fn set_selected_tags(
        &self,
        tags: Option<std::collections::HashSet<TagId>>,
    ) -> Result<(), AppError> {
        self.send(AppCommand::SetSelectedTags(tags))
    }

    pub fn refresh_all_peer_statuses(&self) -> Result<(), AppError> {
        self.send(AppCommand::RefreshAllPeerStatuses)
    }

    pub fn toggle_album_sort(&self, attribute: AlbumSortAttribute) -> Result<(), AppError> {
        self.send(AppCommand::ToggleAlbumSort(attribute))
    }

    pub fn view_album(&self, album_id: impl Into<AlbumId>) -> Result<(), AppError> {
        self.send(AppCommand::ViewAlbum(album_id.into()))
    }

    pub fn back_from_album(&self) -> Result<(), AppError> {
        self.send(AppCommand::BackFromAlbum)
    }

    pub fn view_artist(&self, artist_id: impl Into<ArtistId>) -> Result<(), AppError> {
        self.send(AppCommand::ViewArtist(artist_id.into()))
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

fn default_device_name() -> String {
    std::env::var("HOSTNAME")
        .or_else(|_| std::env::var("COMPUTERNAME"))
        .ok()
        .filter(|name| !name.trim().is_empty())
        .unwrap_or_else(|| "Tape".to_owned())
}

fn default_files_path_for_db(db_path: &Path) -> PathBuf {
    db_path
        .parent()
        .map(|parent| parent.join("files"))
        .unwrap_or_else(|| PathBuf::from("./files"))
}

fn default_registry_db_path_for_db(db_path: &Path) -> PathBuf {
    db_path
        .parent()
        .map(|parent| parent.join("tape-device.db"))
        .unwrap_or_else(|| PathBuf::from("tape-device.db"))
}

fn default_artwork_cache_dir_for_db(db_path: &Path) -> PathBuf {
    let stem = db_path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .filter(|stem| !stem.is_empty())
        .unwrap_or("catalog");

    db_path
        .parent()
        .map(|parent| parent.join(format!("{stem}.artwork")))
        .unwrap_or_else(|| PathBuf::from(format!("{stem}.artwork")))
}

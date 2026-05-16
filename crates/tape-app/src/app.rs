use std::path::{Path, PathBuf};
use std::sync::Arc;

use tape_catalog::{Catalog, CatalogConfig, CatalogService};
use tape_core::{DeviceId, NodeId};
use tape_playback::{AudioBackend, PlaybackEngine, PlaybackEvent, PlaybackService};
use tape_replication::{
    BlobTransferService, ConnectionService, ReplicationService, RustBlobTransferService,
    RustConnectionService, RustMetadataSyncService,
};
use tape_storage::{NativeTapeStorage, TapeStorage, TapeStorageConfig};
use tokio::runtime::{Builder, Runtime};
use tokio::sync::{broadcast, mpsc, watch};

use crate::api::AppCommand;
use crate::controllers::AppController;
use crate::{
    AppError, AppMode, AppState, AppViewModel, HomeState, LibraryInfoViewModel, LibraryViewModel,
    PlayerViewModel, ReplicationViewModel, SearchBarViewModel, SetupState, StatusViewModel,
    TagsViewModel, TracklistViewModel, ViewNode,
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
    pub(crate) home_view: watch::Receiver<AppViewModel>,
    pub(crate) mode_view: watch::Receiver<AppMode>,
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
        let startup_empty = native_storage.library().is_none();
        if let Some(active_library) = native_storage.library() {
            config.db_path = active_library.db_path;
            config.library_name = active_library.label;
        }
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
        let (home_view_tx, home_view_rx) = watch::channel(AppViewModel::default());
        let (mode_view_tx, mode_view_rx) = watch::channel(if startup_empty {
            AppMode::Setup
        } else {
            AppMode::Home
        });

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
            home_view_tx,
            mode_view_tx,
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
                home_view: home_view_rx,
                mode_view: mode_view_rx,
            }),
        })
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
        let (_, home_view_rx) = watch::channel(AppViewModel::default());
        let (_, mode_view_rx) = watch::channel(AppMode::Error);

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
                home_view: home_view_rx,
                mode_view: mode_view_rx,
            }),
        }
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

    pub fn mode(&self) -> ViewNode<AppMode> {
        ViewNode::from_receiver(self.inner.mode_view.clone())
    }

    pub fn state(&self) -> AppState {
        match self.inner.mode_view.borrow().clone() {
            AppMode::Error => {
                AppState::Error(ViewNode::from_receiver(self.inner.status_view.clone()))
            }
            AppMode::Setup => AppState::Setup(SetupState {
                replication: ViewNode::from_receiver(self.inner.replication_view.clone()),
                status: ViewNode::from_receiver(self.inner.status_view.clone()),
            }),
            AppMode::Home => AppState::Home(HomeState {
                root: ViewNode {
                    view: self.home_view(),
                    updates: self.inner.home_view.clone(),
                },
                player: ViewNode::from_receiver(self.inner.player_view.clone()),
                library: ViewNode::from_receiver(self.inner.library_view.clone()),
                tracklist: ViewNode::from_receiver(self.inner.tracklist_view.clone()),
                search: ViewNode::from_receiver(self.inner.search_view.clone()),
                tags: ViewNode::from_receiver(self.inner.tags_view.clone()),
                status: ViewNode::from_receiver(self.inner.status_view.clone()),
                replication: ViewNode::from_receiver(self.inner.replication_view.clone()),
                library_info: ViewNode::from_receiver(self.inner.library_info_view.clone()),
            }),
        }
    }

    fn home_view(&self) -> AppViewModel {
        let replication = self.inner.replication_view.borrow().clone();
        let mut library_info = self.inner.library_info_view.borrow().clone();
        library_info.last_error = self
            .inner
            .status_view
            .borrow()
            .clone()
            .last_error
            .or_else(|| replication.last_error.clone());
        library_info.replication = replication;

        AppViewModel {
            player: self.inner.player_view.borrow().clone(),
            library: self.inner.library_view.borrow().clone(),
            tracklist: self.inner.tracklist_view.borrow().clone(),
            search: self.inner.search_view.borrow().clone(),
            tags: self.inner.tags_view.borrow().clone(),
            library_info,
        }
    }

    pub fn dispatch(&self, command: AppCommand) -> Result<(), AppError> {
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

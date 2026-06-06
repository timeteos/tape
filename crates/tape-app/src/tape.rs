use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use tokio::runtime::{Builder, Runtime};
use tokio::sync::{mpsc, watch};

use crate::commands::RuntimeCommand;
use crate::controllers::app::catalog;
use crate::file_transfer::{
    FileTransferEvent, FileTransferFuture, FileTransferId, FileTransferRequests,
    FileTransferService, FileTransferState, TransferWatch,
};
use crate::library_storage::{ArtworkThumbnailSpec, LibraryStorageFuture, LibraryStorageService};
use crate::managers::ConfigStore;
use crate::managers::{DownloadManager, SyncManager};
use crate::modes::app::AppState;
use crate::modes::setup::SetupState;
use crate::runtime::RuntimeNode;
use crate::{
    AppCommand, AppError, AppView, CommandSender, CommandView, Library, SetupCommand, SetupView,
    ViewNode,
};
use tape_playback::{AudioBackend, DummyAudioBackend, PlaybackEngine};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TapeAppConfig {
    pub device_id: String,
    pub device_name: String,
    pub db_path: PathBuf,
    pub library_name: String,
    pub files_path: PathBuf,
}

#[derive(Clone)]
pub struct TapeAppServices {
    pub file_transfer: Arc<dyn FileTransferService>,
    pub library_storage: Arc<dyn LibraryStorageService>,
    pub audio_backend: Arc<dyn AudioBackendFactory>,
}

impl Default for TapeAppServices {
    fn default() -> Self {
        Self {
            file_transfer: Arc::new(UnavailableFileTransferService),
            library_storage: Arc::new(UnavailableLibraryStorageService),
            audio_backend: Arc::new(DummyAudioBackendFactory),
        }
    }
}

pub trait AudioBackendFactory: Send + Sync {
    fn create(&self) -> Result<Box<dyn AudioBackend>, AppError>;
}

impl TapeAppConfig {
    pub fn new(device_id: impl Into<String>, db_path: impl Into<PathBuf>) -> Self {
        let db_path = db_path.into();
        Self {
            device_id: device_id.into(),
            device_name: default_device_name(),
            library_name: "Tape Library".to_owned(),
            files_path: default_files_path_for_db(&db_path),
            db_path,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TapeMode {
    Loading,
    Error,
    Setup,
    App,
}

#[derive(Clone)]
pub enum StateView {
    Loading(ViewNode<String>),
    Error(String),
    Setup(CommandView<SetupCommand, SetupView>),
    App(CommandView<AppCommand, AppView>),
}

#[derive(Clone)]
pub struct TapeApp {
    pub(crate) inner: Arc<TapeAppInner>,
}

pub(crate) struct TapeAppInner {
    pub(crate) config: TapeAppConfig,
    pub(crate) services: TapeAppServices,
    #[allow(dead_code)]
    pub(crate) config_store: ConfigStore,
    pub(crate) _runtime: Runtime,
    pub(crate) command_rx: Mutex<mpsc::UnboundedReceiver<RuntimeCommand>>,
    pub(crate) commands: mpsc::UnboundedSender<RuntimeCommand>,
    pub(crate) state: RuntimeNode<TapeState>,
}

#[derive(Clone)]
pub(crate) enum TapeState {
    Loading(RuntimeNode<String>),
    Error(String),
    Setup(SetupState),
    App(AppState),
}

impl TapeApp {
    pub fn open(config: TapeAppConfig) -> Result<Self, AppError> {
        Self::open_with_services(config, TapeAppServices::default())
    }

    pub fn open_with_services(
        config: TapeAppConfig,
        services: TapeAppServices,
    ) -> Result<Self, AppError> {
        eprintln!(
            "[tape-app] opening config store {}",
            config.db_path.display()
        );
        let runtime = Builder::new_multi_thread()
            .enable_all()
            .build()
            .map_err(|error| AppError::new(format!("failed to build tokio runtime: {error}")))?;
        let config_store = runtime
            .block_on(ConfigStore::open(config.db_path.clone()))
            .map_err(|error| AppError::new(format!("failed to open config store: {error}")))?;
        runtime
            .block_on(config_store.reconcile_file_transfers(services.file_transfer.as_ref()))
            .map_err(|error| {
                AppError::new(format!("failed to reconcile file transfers: {error}"))
            })?;

        let active_library = runtime
            .block_on(config_store.active_library())
            .map_err(|error| AppError::new(format!("failed to read active library: {error}")))?;
        let initial_state = if let Some(library_info) = active_library {
            eprintln!(
                "[tape-app] opening active library id={} name={} db={}",
                library_info.id,
                library_info.name,
                library_info.db_path.display()
            );
            let library = runtime
                .block_on(config_store.load_db(
                    library_info,
                    config.device_id.clone(),
                    config.device_name.clone(),
                    services.library_storage.clone(),
                ))
                .map_err(|error| {
                    AppError::new(format!("failed to open active library: {error}"))
                })?;
            let initial_catalog = runtime
                .block_on(catalog::catalog_view(&library, catalog::default_query()))
                .map_err(|error| {
                    AppError::new(format!("failed to load initial catalog view: {error}"))
                })?;
            let playback = create_playback_service(&services, &library)
                .map_err(|error| AppError::new(format!("failed to create playback: {error}")))?;
            eprintln!("[tape-app] entering app mode from startup");
            TapeState::App(AppState::new_with_catalog(
                library,
                DownloadManager::new(
                    config_store.clone(),
                    services.file_transfer.clone(),
                    services.library_storage.clone(),
                ),
                SyncManager::new(services.file_transfer.clone()),
                playback,
                initial_catalog,
            ))
        } else {
            eprintln!("[tape-app] no active library configured; entering setup");
            eprintln!("[tape-app] entering setup mode from startup");
            TapeState::Setup(SetupState::new(
                config.device_name.clone(),
                config.device_id.clone(),
            ))
        };

        Ok(Self::with_state(
            config,
            services,
            config_store,
            runtime,
            initial_state,
        ))
    }

    pub fn open_with_audio_backend(
        config: TapeAppConfig,
        backend: impl AudioBackend + 'static,
    ) -> Result<Self, AppError> {
        Self::open_with_services(
            config,
            TapeAppServices {
                audio_backend: Arc::new(SingleAudioBackendFactory::new(backend)),
                ..TapeAppServices::default()
            },
        )
    }

    pub fn view_state(&self) -> StateView {
        match self.inner.state.current() {
            TapeState::Loading(message) => StateView::Loading(message.view_node()),
            TapeState::Error(message) => StateView::Error(message),
            TapeState::Setup(setup) => StateView::Setup(
                setup.to_command_view(self.command_sender(TapeMode::Setup, RuntimeCommand::Setup)),
            ),
            TapeState::App(app) => StateView::App(
                app.to_command_view(self.command_sender(TapeMode::App, RuntimeCommand::App)),
            ),
        }
    }

    pub fn mode(&self) -> TapeMode {
        self.inner.state.current().mode()
    }

    pub fn config(&self) -> &TapeAppConfig {
        &self.inner.config
    }

    pub fn db_path(&self) -> &Path {
        &self.inner.config.db_path
    }

    pub fn show_loading(&self, message: impl Into<String>) {
        self.set_state(TapeState::Loading(RuntimeNode::named(
            "loading.message",
            message.into(),
        )));
    }

    pub fn show_error(&self, message: impl Into<String>) {
        self.set_state(TapeState::Error(message.into()));
    }

    pub fn enter_app(&self, library: Library) {
        if let Err(error) = self.inner._runtime.block_on(self.enter_app_async(library)) {
            self.show_error(error.message);
        }
    }

    pub(crate) async fn enter_app_async(&self, library: Library) -> Result<(), AppError> {
        eprintln!(
            "[tape-app] entering app mode library_id={} name={} db={}",
            library.info.id,
            library.info.name,
            library.info.db_path.display()
        );
        let initial_catalog = catalog::catalog_view(&library, catalog::default_query()).await?;
        let playback = match create_playback_service(&self.inner.services, &library) {
            Ok(playback) => playback,
            Err(error) => {
                return Err(AppError::new(format!(
                    "failed to create playback: {}",
                    error.message
                )));
            }
        };
        self.set_state(TapeState::App(AppState::new_with_catalog(
            library,
            DownloadManager::new(
                self.inner.config_store.clone(),
                self.inner.services.file_transfer.clone(),
                self.inner.services.library_storage.clone(),
            ),
            SyncManager::new(self.inner.services.file_transfer.clone()),
            playback,
            initial_catalog,
        )));
        Ok(())
    }

    pub fn enter_setup(&self) {
        eprintln!("[tape-app] entering setup mode");
        self.set_state(TapeState::Setup(SetupState::new(
            self.inner.config.device_name.clone(),
            self.inner.config.device_id.clone(),
        )));
    }

    fn set_state(&self, state: TapeState) {
        eprintln!("[tape-app] publishing app state mode={:?}", state.mode());
        self.inner.state.publish(state);
    }

    fn with_state(
        config: TapeAppConfig,
        services: TapeAppServices,
        config_store: ConfigStore,
        runtime: Runtime,
        state: TapeState,
    ) -> Self {
        let (commands, command_rx) = mpsc::unbounded_channel();

        Self {
            inner: Arc::new(TapeAppInner {
                config,
                services,
                config_store,
                _runtime: runtime,
                command_rx: Mutex::new(command_rx),
                commands,
                state: RuntimeNode::named("tape.state", state),
            }),
        }
    }

    fn command_sender<C>(
        &self,
        expected_mode: TapeMode,
        map: fn(C) -> RuntimeCommand,
    ) -> CommandSender<C> {
        CommandSender::new(
            self.inner.commands.clone(),
            self.inner.state.view_node().updates,
            expected_mode,
            map,
        )
    }
}

struct DummyAudioBackendFactory;

impl AudioBackendFactory for DummyAudioBackendFactory {
    fn create(&self) -> Result<Box<dyn AudioBackend>, AppError> {
        Ok(Box::new(DummyAudioBackend::default()))
    }
}

struct SingleAudioBackendFactory {
    backend: Mutex<Option<Box<dyn AudioBackend>>>,
}

impl SingleAudioBackendFactory {
    fn new(backend: impl AudioBackend + 'static) -> Self {
        Self {
            backend: Mutex::new(Some(Box::new(backend))),
        }
    }
}

impl AudioBackendFactory for SingleAudioBackendFactory {
    fn create(&self) -> Result<Box<dyn AudioBackend>, AppError> {
        self.backend
            .lock()
            .map_err(|_| AppError::new("audio backend is unavailable"))?
            .take()
            .ok_or_else(|| AppError::new("audio backend was already attached to a library"))
    }
}

fn create_playback_service(
    services: &TapeAppServices,
    library: &Library,
) -> Result<Arc<dyn tape_playback::PlaybackService>, AppError> {
    let backend = services.audio_backend.create()?;
    Ok(Arc::new(PlaybackEngine::with_boxed_backend(
        Arc::new(library.catalog.clone()),
        backend,
    )))
}

struct UnavailableFileTransferService;

impl FileTransferService for UnavailableFileTransferService {
    fn subscribe<'a>(
        &'a self,
        transfer_id: &'a FileTransferId,
    ) -> FileTransferFuture<'a, Result<TransferWatch, AppError>> {
        Box::pin(async move {
            let (_tx, rx) = watch::channel(FileTransferEvent {
                state: FileTransferState::Failed,
                transfer_id: transfer_id.clone(),
                source: None,
                last_error: Some("file transfer service is not configured for this app".to_owned()),
            });
            Ok(rx)
        })
    }

    fn enqueue<'a>(
        &'a self,
        _request: FileTransferRequests,
    ) -> FileTransferFuture<'a, Result<(), AppError>> {
        Box::pin(async move {
            Err(AppError::new(
                "file transfer service is not configured for this app",
            ))
        })
    }

    fn cancel<'a>(&'a self, _id: FileTransferId) -> FileTransferFuture<'a, Result<(), AppError>> {
        Box::pin(async move {
            Err(AppError::new(
                "file transfer service is not configured for this app",
            ))
        })
    }

    fn reconcile<'a>(&'a self) -> FileTransferFuture<'a, Result<(), AppError>> {
        Box::pin(async move { Ok(()) })
    }
}

struct UnavailableLibraryStorageService;

impl LibraryStorageService for UnavailableLibraryStorageService {
    fn ensure_roots<'a>(&'a self) -> LibraryStorageFuture<'a, Result<(), AppError>> {
        Box::pin(async move {
            Err(AppError::new(
                "library storage service is not configured for this app",
            ))
        })
    }

    fn artwork_thumbnail_specs(&self) -> Vec<ArtworkThumbnailSpec> {
        Vec::new()
    }

    fn audio_path(&self, _blob_id: &tape_core::BlobId, _file_extension: Option<&str>) -> PathBuf {
        PathBuf::new()
    }

    fn audio_uri(&self, blob_id: &tape_core::BlobId, file_extension: Option<&str>) -> String {
        self.audio_path(blob_id, file_extension)
            .display()
            .to_string()
    }

    fn artwork_original_path(
        &self,
        _blob_id: &tape_core::BlobId,
        _file_extension: Option<&str>,
    ) -> PathBuf {
        PathBuf::new()
    }

    fn artwork_original_uri(
        &self,
        blob_id: &tape_core::BlobId,
        file_extension: Option<&str>,
    ) -> String {
        self.artwork_original_path(blob_id, file_extension)
            .display()
            .to_string()
    }

    fn artwork_thumbnail_path(
        &self,
        _blob_id: &tape_core::BlobId,
        _spec: ArtworkThumbnailSpec,
    ) -> PathBuf {
        PathBuf::new()
    }

    fn artwork_thumbnail_uri(
        &self,
        blob_id: &tape_core::BlobId,
        spec: ArtworkThumbnailSpec,
    ) -> String {
        self.artwork_thumbnail_path(blob_id, spec)
            .display()
            .to_string()
    }
}

impl TapeState {
    pub(crate) fn mode(&self) -> TapeMode {
        match self {
            Self::Loading(_) => TapeMode::Loading,
            Self::Error(_) => TapeMode::Error,
            Self::Setup(_) => TapeMode::Setup,
            Self::App(_) => TapeMode::App,
        }
    }
}

fn default_device_name() -> String {
    std::env::var("HOSTNAME")
        .or_else(|_| std::env::var("COMPUTERNAME"))
        .ok()
        .filter(|name| !name.trim().is_empty())
        .unwrap_or_else(|| format!("tape-{}", &uuid::Uuid::new_v4().to_string()[..8]))
}

fn default_files_path_for_db(db_path: &Path) -> PathBuf {
    db_path
        .parent()
        .map(|parent| parent.join("files"))
        .unwrap_or_else(|| PathBuf::from("files"))
}

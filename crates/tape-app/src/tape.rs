use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use tokio::runtime::{Builder, Handle, Runtime};
use tokio::sync::{mpsc, watch};

use crate::commands::{RuntimeCommand, SessionCommand};
use crate::controllers::app::{catalog, tags};
use crate::controllers::run_controller;
use crate::file_transfer::{
    FileTransferEvent, FileTransferFuture, FileTransferId, FileTransferRequests,
    FileTransferService, FileTransferState, TransferWatch,
};
use crate::library_storage::{ArtworkThumbnailSpec, LibraryStorageFuture, LibraryStorageService};
use crate::managers::ConfigStore;
use crate::managers::{DownloadManager, SyncManager};
use crate::modes::app::AppState;
use crate::modes::catalog_state::CatalogState;
use crate::modes::setup::SetupState;
use crate::runtime::RuntimeNode;
use crate::{
    AppCommand, AppError, AppView, CommandSender, CommandView, Library, SetupCommand, SetupView,
    ViewNode,
};
use tape_playback::{AudioBackend, DummyAudioBackend, PlaybackEngine};
use tape_replication::{
    ConnectionFuture, ConnectionService, ConnectionSnapshot, PairedPeer, PeerWatch,
    ReplicationError,
};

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
    pub connection: Arc<dyn ConnectionService>,
    pub file_transfer: Arc<dyn FileTransferService>,
    pub library_storage: Arc<dyn LibraryStorageService>,
    pub audio_backend: Arc<dyn AudioBackendFactory>,
}

impl Default for TapeAppServices {
    fn default() -> Self {
        Self {
            connection: Arc::new(UnavailableConnectionService),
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
        // Prefer the host name, but keep generated device names stable for this config instance.
        let device_name = std::env::var("HOSTNAME")
            .or_else(|_| std::env::var("COMPUTERNAME"))
            .ok()
            .filter(|name| !name.trim().is_empty())
            .unwrap_or_else(|| format!("tape-{}", &uuid::Uuid::new_v4().to_string()[..8]));
        // By default, library files live beside the app database.
        let files_path = db_path
            .parent()
            .map(|parent| parent.join("files"))
            .unwrap_or_else(|| PathBuf::from("files"));
        Self {
            device_id: device_id.into(),
            device_name,
            library_name: "Tape Library".to_owned(),
            files_path,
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

/// Identifies one period of time spent in a single `TapeState`.
///
/// Every state transition (entering setup, entering the app with a library,
/// showing an error, ...) starts a new session with a larger `generation`,
/// even when the mode stays the same (e.g. switching from one library to
/// another). Frontends watch it with [`TapeApp::watch_session`] and re-read
/// [`TapeApp::view_state`] whenever it changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Session {
    pub generation: u64,
    pub mode: TapeMode,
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
    pub(crate) commands: mpsc::UnboundedSender<SessionCommand>,
    pub(crate) state: RuntimeNode<TapeState>,
    /// Published after `state` on every transition; see [`Session`].
    session: watch::Sender<Session>,
    /// Serializes transitions so `state` and `session` always move together.
    transition: Mutex<()>,
    /// Handle to the app runtime, for spawning background work from any thread.
    pub(crate) runtime: Handle,
    /// The runtime itself; only taken out in `Drop`.
    owned_runtime: Option<Runtime>,
}

impl Drop for TapeAppInner {
    fn drop(&mut self) {
        // The last `TapeApp` may be released on one of the runtime's own worker
        // threads (e.g. by the controller task). A plain `Runtime` drop blocks
        // and panics in that context; `shutdown_background` does neither.
        if let Some(runtime) = self.owned_runtime.take() {
            runtime.shutdown_background();
        }
    }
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
            let playback = create_playback_service(&services, &library)
                .map_err(|error| AppError::new(format!("failed to create playback: {error}")))?;
            let peers = runtime
                .block_on(services.start_connections(&library))
                .map_err(|error| {
                    AppError::new(format!("failed to start peer connections: {error}"))
                })?;
            let downloads = DownloadManager::new(
                config_store.clone(),
                services.file_transfer.clone(),
                services.library_storage.clone(),
            );
            runtime
                .block_on(downloads.start(&library))
                .map_err(|error| AppError::new(format!("failed to resume downloads: {error}")))?;
            let initial_catalog = runtime
                .block_on(catalog::catalog_view(&library, &CatalogState::default()))
                .map_err(|error| {
                    AppError::new(format!("failed to load initial catalog view: {error}"))
                })?;
            let initial_tags = runtime
                .block_on(tags::tags_view(&library))
                .map_err(|error| AppError::new(format!("failed to load initial tags: {error}")))?;
            eprintln!("[tape-app] entering app mode from startup");
            let state = AppState::new_with_catalog(
                library,
                downloads,
                SyncManager::new(services.connection.clone()),
                playback,
                initial_catalog,
                initial_tags,
            );
            state.publish_peer_updates(runtime.handle(), peers);
            TapeState::App(state)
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
        let (session, state) = self.current_session_state();
        match state {
            TapeState::Loading(message) => StateView::Loading(message.view_node()),
            TapeState::Error(message) => StateView::Error(message),
            TapeState::Setup(setup) => StateView::Setup(
                setup.to_command_view(self.command_sender(session, RuntimeCommand::Setup)),
            ),
            TapeState::App(app) => StateView::App(
                app.to_command_view(self.command_sender(session, RuntimeCommand::App)),
            ),
        }
    }

    /// A consistent snapshot of the current session and its state.
    pub(crate) fn current_session_state(&self) -> (Session, TapeState) {
        let _transition = self
            .inner
            .transition
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        (self.session(), self.inner.state.current())
    }

    pub fn mode(&self) -> TapeMode {
        self.inner.state.current().mode()
    }

    /// The current session (generation + mode).
    pub fn session(&self) -> Session {
        *self.inner.session.borrow()
    }

    /// Subscribe to state transitions.
    ///
    /// The receiver is notified after the new state is installed, so calling
    /// [`TapeApp::view_state`] once `changed()` resolves always observes the
    /// new state (or a newer one). Subscribe *before* reading the initial
    /// `view_state()` so that no transition can slip in between.
    pub fn watch_session(&self) -> watch::Receiver<Session> {
        self.inner.session.subscribe()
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

    pub(crate) async fn enter_app_async(&self, library: Library) -> Result<(), AppError> {
        eprintln!(
            "[tape-app] entering app mode library_id={} name={} db={}",
            library.info.id,
            library.info.name,
            library.info.db_path.display()
        );
        let playback = match create_playback_service(&self.inner.services, &library) {
            Ok(playback) => playback,
            Err(error) => {
                return Err(AppError::new(format!(
                    "failed to create playback: {}",
                    error.message
                )));
            }
        };
        let peers = self
            .inner
            .services
            .start_connections(&library)
            .await
            .map_err(|error| AppError::new(format!("failed to start peer connections: {error}")))?;
        let downloads = DownloadManager::new(
            self.inner.config_store.clone(),
            self.inner.services.file_transfer.clone(),
            self.inner.services.library_storage.clone(),
        );
        downloads
            .start(&library)
            .await
            .map_err(|error| AppError::new(format!("failed to resume downloads: {error}")))?;
        let initial_catalog = catalog::catalog_view(&library, &CatalogState::default()).await?;
        let initial_tags = tags::tags_view(&library).await?;
        let state = AppState::new_with_catalog(
            library,
            downloads,
            SyncManager::new(self.inner.services.connection.clone()),
            playback,
            initial_catalog,
            initial_tags,
        );
        state.publish_peer_updates(&self.inner.runtime, peers);
        self.set_state(TapeState::App(state));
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
        let _transition = self
            .inner
            .transition
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let session = Session {
            generation: self.inner.session.borrow().generation + 1,
            mode: state.mode(),
        };
        eprintln!(
            "[tape-app] publishing app state mode={:?} generation={}",
            session.mode, session.generation
        );
        let previous = self.inner.state.current();
        self.inner.state.replace(state);
        self.inner.session.send_replace(session);
        previous.shutdown();
    }

    fn with_state(
        config: TapeAppConfig,
        services: TapeAppServices,
        config_store: ConfigStore,
        runtime: Runtime,
        state: TapeState,
    ) -> Self {
        let (commands, command_rx) = mpsc::unbounded_channel();
        let handle = runtime.handle().clone();
        let (session, _) = watch::channel(Session {
            generation: 0,
            mode: state.mode(),
        });
        let inner = Arc::new(TapeAppInner {
            config,
            services,
            config_store,
            commands,
            state: RuntimeNode::named("tape.state", state),
            session,
            transition: Mutex::new(()),
            runtime: handle.clone(),
            owned_runtime: Some(runtime),
        });
        handle.spawn(run_controller(Arc::downgrade(&inner), command_rx));

        Self { inner }
    }

    fn command_sender<C>(
        &self,
        session: Session,
        map: fn(C) -> RuntimeCommand,
    ) -> CommandSender<C> {
        CommandSender::new(
            self.inner.commands.clone(),
            self.inner.session.subscribe(),
            session.generation,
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

struct UnavailableConnectionService;

impl ConnectionService for UnavailableConnectionService {
    fn watch_peers(&self) -> PeerWatch {
        let (_tx, rx) = watch::channel(ConnectionSnapshot::default());
        rx
    }

    fn start<'a>(
        &'a self,
        _catalog: Arc<tape_catalog::Catalog>,
    ) -> ConnectionFuture<'a, Result<(), ReplicationError>> {
        Box::pin(async { Ok(()) })
    }

    fn start_pairing<'a>(
        &'a self,
    ) -> ConnectionFuture<'a, Result<tape_replication::PairingSession, ReplicationError>> {
        Box::pin(async {
            Err(ReplicationError::new(
                "connection service is not configured for this app",
            ))
        })
    }

    fn stop_pairing<'a>(&'a self) -> ConnectionFuture<'a, Result<(), ReplicationError>> {
        Box::pin(async { Ok(()) })
    }

    fn set_peers<'a>(
        &'a self,
        _peers: Vec<PairedPeer>,
    ) -> ConnectionFuture<'a, Result<(), ReplicationError>> {
        Box::pin(async { Ok(()) })
    }

    fn request<'a>(
        &'a self,
        _peer_id: tape_core::PeerId,
        _request: tape_replication::ControlRequest,
    ) -> ConnectionFuture<'a, Result<tape_replication::ControlResponse, ReplicationError>> {
        Box::pin(async {
            Err(ReplicationError::new(
                "connection service is not configured for this app",
            ))
        })
    }

    fn broadcast<'a>(
        &'a self,
        _request: tape_replication::ControlRequest,
    ) -> ConnectionFuture<'a, Vec<tape_replication::BroadcastResponse>> {
        Box::pin(async { Vec::new() })
    }
}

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
    /// Surface an error from a command handler in the active mode's status.
    pub(crate) fn report_error(&self, message: String) {
        match self {
            Self::App(state) => state.publish_last_error(message),
            Self::Setup(state) => state.publish_last_error(message),
            Self::Loading(_) | Self::Error(_) => {}
        }
    }

    fn shutdown(&self) {
        match self {
            Self::App(state) => state.shutdown(),
            Self::Setup(state) => state.shutdown(),
            Self::Loading(_) | Self::Error(_) => {}
        }
    }

    pub(crate) fn mode(&self) -> TapeMode {
        match self {
            Self::Loading(_) => TapeMode::Loading,
            Self::Error(_) => TapeMode::Error,
            Self::Setup(_) => TapeMode::Setup,
            Self::App(_) => TapeMode::App,
        }
    }
}

impl TapeAppServices {
    async fn start_connections(&self, library: &Library) -> Result<PeerWatch, ReplicationError> {
        let peers = library
            .catalog
            .known_peers()
            .await
            .map_err(|error| ReplicationError::new(error.to_string()))?
            .into_iter()
            // A peer without a valid network address cannot have a control session yet.
            .filter_map(|peer| {
                let replication_address = peer.last_replication_address?.parse().ok()?;
                let pairing_address = peer
                    .last_pairing_address
                    .and_then(|address| address.parse().ok())
                    .unwrap_or(replication_address);
                Some(PairedPeer {
                    node_id: peer.node_id,
                    device_id: peer.device_id,
                    device_name: peer.last_device_name,
                    pairing_address,
                    replication_address,
                    library: None,
                })
            })
            .collect();
        self.connection.set_peers(peers).await?;
        self.connection
            .start(Arc::new(library.catalog.clone()))
            .await?;
        Ok(self.connection.watch_peers())
    }
}

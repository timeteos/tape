use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use tokio::runtime::{Builder, Handle, Runtime};
use tokio::sync::{mpsc, watch};

use crate::commands::{RuntimeCommand, SessionCommand};
use crate::controllers::app::{catalog, tags};
use crate::controllers::run_controller;
use crate::importer::Importer;
use crate::library_storage::{ArtworkThumbnailSpec, LibraryStorageFuture, LibraryStorageService};
use crate::managers::ConfigStore;
use crate::modes::app::AppState;
use crate::modes::catalog_state::CatalogState;
use crate::modes::setup::SetupState;
pub use crate::player::PlayerFactory;
use crate::runtime::{RuntimeNode, close_deadline, run_on_runtime, wait_for_shutdown};
use crate::sync::{AppNetwork, refresh_members, start_library_sync};
use crate::{
    AppCommand, AppError, AppResult, AppView, CollectionKind, CommandSender, CommandView,
    DownloadPlan, DownloadScope, Library, RemovalPlan, SetupCommand, SetupView, StorageViewModel,
};
use tape_core::ops::DeviceId;

/// How the UI shows a device id: 16 hex digits, as in track ids.
pub(crate) fn device_text(id: DeviceId) -> String {
    format!("{:016x}", id.0)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TapeAppConfig {
    /// An identifier the operating system gives this machine (Linux
    /// `/etc/machine-id`, Android `ANDROID_ID`, ...). Not the device id:
    /// that one is drawn at random and kept in the config store, and only
    /// compared against this to notice the data moved to another machine.
    pub machine_id: String,
    /// Initial native name. An empty name uses the persisted fallback.
    /// Live reads come from TapeAppServices::device_name.
    pub device_name: String,
    pub db_path: PathBuf,
    pub library_name: String,
    pub files_path: PathBuf,
    /// Port to sync with other devices on (`0` asks the OS for a free port);
    /// `None` disables syncing.
    pub network_port: Option<u16>,
    /// Find members on the local network when their address changed
    /// (ADR 0004); `None` disables it. The apps use the default.
    pub discovery: Option<tape_network::discovery::DiscoveryConfig>,
}

#[derive(Clone)]
pub struct TapeAppServices {
    pub library_storage: Arc<dyn LibraryStorageService>,
    /// Reads the current system name; mobile may provide a native reader.
    pub device_name: Arc<dyn crate::DeviceNameProvider>,
    pub notifications: Arc<dyn crate::Notifications>,
    /// Makes the platform's player (ADR 0007). The default is the simulated
    /// one, which plays nothing.
    pub player: Arc<dyn PlayerFactory>,
    /// The device's importer, if it can import (ADR 0006): the desktop app
    /// gives one, mobile none.
    pub importer: Option<Arc<dyn Importer>>,
}

impl Default for TapeAppServices {
    fn default() -> Self {
        Self {
            library_storage: Arc::new(UnavailableLibraryStorageService),
            device_name: Arc::new(tape_device_name::SystemDeviceName),
            notifications: Arc::new(tape_notifications::Unavailable),
            player: Arc::new(crate::player::SimPlayerFactory),
            importer: None,
        }
    }
}

impl TapeAppConfig {
    /// Where imports write their copies before moving them into place: next
    /// to the app's files, on the same disk.
    pub(crate) fn import_scratch(&self) -> PathBuf {
        self.files_path.join("import")
    }
}

impl TapeAppConfig {
    pub fn new(machine_id: impl Into<String>, db_path: impl Into<PathBuf>) -> Self {
        let db_path = db_path.into();
        let device_name = tape_device_name::system_device_name().unwrap_or_default();
        // By default, library files live beside the app database.
        let files_path = db_path
            .parent()
            .map(|parent| parent.join("files"))
            .unwrap_or_else(|| PathBuf::from("files"));
        Self {
            machine_id: machine_id.into(),
            device_name,
            library_name: "Tape Library".to_owned(),
            files_path,
            db_path,
            network_port: None,
            discovery: None,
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
#[allow(clippy::large_enum_variant)]
pub enum StateView {
    Loading(String),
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
    /// This device's identity and network (see `crate::sync`).
    pub(crate) network: Arc<AppNetwork>,
    pub(crate) services: TapeAppServices,
    pub(crate) config_store: ConfigStore,
    pub(crate) commands: mpsc::UnboundedSender<SessionCommand>,
    pub(crate) state: RuntimeNode<TapeState>,
    /// Published after `state` on every transition; see [`Session`].
    session: watch::Sender<Session>,
    /// Serializes transitions so `state` and `session` always move together.
    transition: Mutex<Transitions>,
    /// Handle to the app runtime, for spawning background work from any thread.
    pub(crate) runtime: Handle,
    /// The runtime itself; only taken out in `Drop`.
    owned_runtime: Option<Runtime>,
}

#[derive(Default)]
struct Transitions {
    quitting: bool,
    closing: Vec<(u64, AppState)>,
}

impl TapeAppInner {
    fn shutdown(&self) {
        let deadline = close_deadline();
        let states = {
            let mut transitions = self.transition.lock().unwrap_or_else(|e| e.into_inner());
            transitions.quitting = true;
            transitions
                .closing
                .retain(|(_, state)| !state.shutdown_finished());
            let mut states: Vec<_> = transitions
                .closing
                .iter()
                .map(|(_, state)| state.clone())
                .collect();
            if let TapeState::App(state) = self.state.current() {
                states.push(state);
            }
            states
        };
        // Start all drains before waiting: the current and replaced libraries
        // share the same overall deadline, rather than each getting three seconds.
        let completions = states
            .iter()
            .map(|state| state.start_shutdown(&self.runtime, deadline))
            .collect();
        run_on_runtime(&self.runtime, deadline, wait_for_shutdown(completions));
    }
}

impl Drop for TapeAppInner {
    fn drop(&mut self) {
        self.shutdown();
        // The last `TapeApp` may be released on one of the runtime's own worker
        // threads (e.g. by the controller task). A plain `Runtime` drop blocks
        // and panics in that context; `shutdown_background` does neither.
        if let Some(runtime) = self.owned_runtime.take() {
            runtime.shutdown_background();
        }
    }
}

#[derive(Clone)]
#[allow(clippy::large_enum_variant)]
pub(crate) enum TapeState {
    Loading(String),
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
        if services.importer.is_some() {
            crate::imports::empty_scratch(&config.import_scratch());
        }
        let runtime = Builder::new_multi_thread()
            .enable_all()
            .build()
            .map_err(|error| AppError::new(format!("failed to build tokio runtime: {error}")))?;
        let config_store = runtime
            .block_on(ConfigStore::open(config.db_path.clone()))
            .map_err(|error| AppError::new(format!("failed to open config store: {error}")))?;
        let mut config = config;
        config.device_name = runtime
            .block_on(config_store.device_name(&config.device_name))
            .map_err(|error| AppError::new(format!("failed to read the device name: {error}")))?;
        let identity = runtime
            .block_on(config_store.device_identity(&config.machine_id))
            .map_err(|error| AppError::new(format!("failed to read the device key: {error}")))?;
        let network = Arc::new(runtime.block_on(AppNetwork::start(
            identity,
            crate::device_name::DeviceName::new(
                config.device_name.clone(),
                services.device_name.clone(),
            ),
            config_store.clone(),
            config.network_port,
            config.discovery.clone(),
            runtime.handle().clone(),
            services.library_storage.clone(),
        )));
        if network.downloads.is_none() {
            // Nothing else settles the files a stopped run was writing.
            runtime.block_on(crate::imports::settle_leftovers(&config_store.files));
        }

        let active_library = runtime
            .block_on(config_store.active_library())
            .map_err(|error| AppError::new(format!("failed to read active library: {error}")))?;
        let Some(library_info) = active_library else {
            eprintln!("[tape-app] no active library configured; entering setup");
            let setup = SetupState::new(config.device_name.clone(), network.identity.peer_id().0);
            return Ok(Self::with_state(
                config,
                network,
                services,
                config_store,
                runtime,
                TapeState::Setup(setup),
            ));
        };

        eprintln!(
            "[tape-app] opening active library id={} name={} db={}",
            library_info.id,
            library_info.name,
            library_info.db_path.display()
        );
        let opened =
            runtime.block_on(config_store.load_db(library_info, services.library_storage.clone()));
        let library = match opened {
            Ok(library) => library,
            Err(error) => {
                // A library that cannot be opened (an interrupted pairing, a
                // damaged file) must not keep the app from starting: create
                // or join one again.
                eprintln!("[tape-app] cannot open the active library ({error}); entering setup");
                let setup =
                    SetupState::new(config.device_name.clone(), network.identity.peer_id().0);
                return Ok(Self::with_state(
                    config,
                    network,
                    services,
                    config_store,
                    runtime,
                    TapeState::Setup(setup),
                ));
            }
        };

        // Entering a library at startup goes through exactly the same path as
        // entering one later (after creating a library).
        let loading = TapeState::Loading(format!("Opening {}...", library.info.name));
        let app = Self::with_state(config, network, services, config_store, runtime, loading);
        app.inner.runtime.block_on(app.enter_app_async(library))?;
        Ok(app)
    }

    pub fn view_state(&self) -> StateView {
        let (session, state) = self.current_session_state();
        match state {
            TapeState::Loading(message) => StateView::Loading(message),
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

    pub fn show_error(&self, message: impl Into<String>) {
        let _ = self.set_state(TapeState::Error(message.into()));
    }

    /// What `Download(scope)` would fetch, for a button or a warning. Reads
    /// only; an error outside a library. Runs on the app's runtime: any
    /// executor may await it.
    pub async fn plan_download(&self, scope: DownloadScope) -> AppResult<DownloadPlan> {
        let state = self.app_state()?;
        let plan = async move { crate::downloads::plan_download(&state, &scope).await };
        self.inner
            .runtime
            .spawn(plan)
            .await
            .map_err(|error| AppError::new(error.to_string()))?
    }

    /// What `DeleteFiles(scope)` would delete, to confirm it first: the same,
    /// with the files no other member has.
    pub async fn plan_removal(&self, scope: DownloadScope) -> AppResult<RemovalPlan> {
        let state = self.app_state()?;
        let plan = async move { crate::downloads::plan_removal(&state, &scope).await };
        self.inner
            .runtime
            .spawn(plan)
            .await
            .map_err(|error| AppError::new(error.to_string()))?
    }

    /// What the library has on this device, by album, artist or tag, and the
    /// disk's space: to choose what to remove.
    pub async fn storage(&self, kind: CollectionKind) -> AppResult<StorageViewModel> {
        let state = self.app_state()?;
        let storage = async move { crate::downloads::storage(&state, kind).await };
        self.inner
            .runtime
            .spawn(storage)
            .await
            .map_err(|error| AppError::new(error.to_string()))?
    }

    fn app_state(&self) -> AppResult<AppState> {
        match self.inner.state.current() {
            TapeState::App(state) => Ok(state),
            _ => Err(AppError::new("no library is open")),
        }
    }

    pub(crate) async fn enter_app_async(&self, library: Library) -> Result<(), AppError> {
        eprintln!(
            "[tape-app] entering app mode library_id={} name={} db={}",
            library.info.id,
            library.info.name,
            library.info.db_path.display()
        );
        // The player is made when something is first played.
        let audio = Arc::new(crate::player::AppPlayer::new(
            self.inner.services.player.clone(),
        ));
        crate::downloads::open_downloading(&library, &self.inner.network.open_catalog).await;
        let failures = crate::downloads::Failures::new();
        let initial_catalog = catalog::catalog_view(&library, &CatalogState::default(), &failures)
            .await
            .map_err(|error| {
                AppError::new(format!(
                    "failed to load initial catalog view: {}",
                    error.message
                ))
            })?;
        let initial_tags = tags::tags_view(&library).await.map_err(|error| {
            AppError::new(format!("failed to load initial tags: {}", error.message))
        })?;
        let state = AppState::new_with_catalog(
            library,
            audio,
            initial_catalog,
            initial_tags,
            self.inner.network.clone(),
            Arc::new(crate::notifications::AppNotifications::new(
                self.inner.services.notifications.clone(),
                self.inner
                    .config_store
                    .notification_preferences()
                    .await
                    .unwrap_or_default(),
            )),
        );
        // Reconcile this membership before publishing the first view.
        if let Err(error) = crate::controllers::app::devices::refresh_name(&state).await {
            eprintln!("[tape-app] cannot refresh device name: {}", error.message);
            state.publish_last_error(error.message);
            refresh_members(&state, &state.library, &self.inner.network).await;
        }
        let session = self
            .set_state(TapeState::App(state.clone()))
            .ok_or_else(|| AppError::new("application is quitting"))?;
        let notification_state = state.clone();
        state.spawn_session_task(&self.inner.runtime, async move {
            notification_state.notifications.run().await;
        });
        state.start_playback_ticker(
            &self.inner.runtime,
            self.command_sender(session, RuntimeCommand::App),
        );
        start_library_sync(
            &state,
            &self.inner.network,
            &self.inner.runtime,
            self.command_sender(session, RuntimeCommand::App),
        );
        crate::downloads::start_downloads(
            &state,
            &self.inner.runtime,
            self.command_sender(session, RuntimeCommand::App),
        );
        crate::file_reports::start_file_reports(
            &state,
            &self.inner.runtime,
            self.command_sender(session, RuntimeCommand::App),
        );
        let imports = self.inner.services.importer.clone().map(|importer| {
            Arc::new(crate::imports::ImportService {
                importer,
                scratch: self.inner.config.import_scratch(),
            })
        });
        crate::imports::start_imports(
            &state,
            imports,
            &self.inner.runtime,
            self.command_sender(session, RuntimeCommand::App),
        );
        Ok(())
    }

    /// End playback and drain its catalog writes before quitting. Repeated
    /// calls are harmless. Commands and all library drains share one three-second
    /// deadline; no new library session can be installed after quitting begins.
    pub fn shutdown(&self) {
        self.inner.shutdown();
    }

    pub fn enter_setup(&self) {
        eprintln!("[tape-app] entering setup mode");
        let _ = self.set_state(TapeState::Setup(SetupState::new(
            self.inner.network.device_name.current(),
            self.inner.network.identity.peer_id().0,
        )));
    }

    fn set_state(&self, state: TapeState) -> Option<Session> {
        let deadline = close_deadline();
        let (session, previous) = {
            let mut transitions = self
                .inner
                .transition
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            if transitions.quitting {
                return None;
            }
            transitions
                .closing
                .retain(|(_, state)| !state.shutdown_finished());
            let previous_session = *self.inner.session.borrow();
            let session = Session {
                generation: previous_session.generation + 1,
                mode: state.mode(),
            };
            let previous = match self.inner.state.current() {
                TapeState::App(previous) => {
                    transitions
                        .closing
                        .push((previous_session.generation, previous.clone()));
                    Some(previous)
                }
                _ => None,
            };
            eprintln!(
                "[tape-app] publishing app state mode={:?} generation={}",
                session.mode, session.generation
            );
            self.inner.state.replace(state);
            self.inner.session.send_replace(session);
            (session, previous)
        };
        if let Some(previous) = previous {
            let finished = previous.start_shutdown(&self.inner.runtime, deadline);
            run_on_runtime(
                &self.inner.runtime,
                deadline,
                wait_for_shutdown(vec![finished]),
            );
            self.inner
                .transition
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .closing
                .retain(|(_, state)| !state.shutdown_finished());
        }
        Some(session)
    }

    fn with_state(
        config: TapeAppConfig,
        network: Arc<AppNetwork>,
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
            network,
            services,
            config_store,
            commands,
            state: RuntimeNode::named("tape.state", state),
            session,
            transition: Mutex::new(Transitions::default()),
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

    fn artwork_original_path(
        &self,
        _blob_id: &tape_core::BlobId,
        _file_extension: Option<&str>,
    ) -> PathBuf {
        PathBuf::new()
    }

    fn artwork_thumbnail_path(
        &self,
        _blob_id: &tape_core::BlobId,
        _spec: ArtworkThumbnailSpec,
    ) -> PathBuf {
        PathBuf::new()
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

    pub(crate) fn mode(&self) -> TapeMode {
        match self {
            Self::Loading(_) => TapeMode::Loading,
            Self::Error(_) => TapeMode::Error,
            Self::Setup(_) => TapeMode::Setup,
            Self::App(_) => TapeMode::App,
        }
    }
}

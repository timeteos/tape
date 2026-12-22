use std::path::PathBuf;
use std::sync::{
    Arc, Mutex, Weak,
    atomic::{AtomicBool, Ordering},
};
use std::time::Instant;

use tokio::runtime::{Builder, Handle, Runtime};
use tokio::sync::{mpsc, watch};

use crate::commands::{RuntimeCommand, SessionCommand};
use crate::controller::run_controller;
use crate::device::Device;
use crate::devices::sync::{refresh_members, start_library_sync};
use crate::files::importer::Importer;
use crate::runtime::{RuntimeNode, close_deadline, run_on_runtime, wait_for_shutdown};
use crate::state::app::AppState;
use crate::state::onboarding::OnboardingState;
use crate::store::library_storage::{ArtworkThumbnailSpec, LibraryStorageService};
use crate::{
    AppCommand, AppError, AppResult, AppView, CollectionKind, CommandSender, CommandView,
    DownloadPlan, DownloadScope, Library, OnboardingCommand, OnboardingView, RemovalPlan,
    StorageViewModel,
};
use tape_core::ops::DeviceId;
pub use tape_player::PlayerFactory;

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
    pub files_path: PathBuf,
    /// Sync with other devices. The network picks its own port.
    pub sync: bool,
    /// Find members on the local network when their address changed
    /// (ADR 0004); `None` disables it. The apps use the default.
    pub discovery: Option<tape_network::discovery::DiscoveryConfig>,
    /// Use Home as the initial catalog view.
    pub opens_on_home: bool,
    /// The rows preloaded from each rail tick on (ADR 0012): what a screen of
    /// the app's longest listing shows, so that a rail drag has rows to show.
    pub rail_rows: usize,
    /// Rows loaded for a listing's initial window before the UI sends `SetRange`
    /// (clamped to `1..=MAX_ROWS`). Desktop defaults to `MAX_ROWS`; mobile uses
    /// a smaller window so opening a listing stays fast.
    pub initial_window_rows: usize,
}

#[derive(Clone)]
pub struct TapeAppServices {
    pub volume: Option<Arc<dyn crate::VolumeControl>>,
    pub library_storage: Arc<dyn LibraryStorageService>,
    /// Reads the current system name; mobile may provide a native reader.
    pub device_name: Arc<dyn crate::DeviceNameProvider>,
    pub notifications: Arc<dyn crate::Notifications>,
    /// Makes the platform's player (ADR 0007). The default is the simulated
    /// one, which plays nothing.
    pub player: Arc<dyn PlayerFactory>,
    /// The device's importer, if it can import (ADR 0006).
    pub importer: Option<Arc<dyn Importer>>,
    /// Direct Wi-Fi connections made by the mobile platform (ADR 0019).
    pub native_links: Option<Arc<dyn tape_rendezvous::NativeLinks>>,
}

impl Default for TapeAppServices {
    fn default() -> Self {
        Self {
            library_storage: Arc::new(UnavailableLibraryStorageService),
            device_name: Arc::new(tape_device_name::SystemDeviceName),
            notifications: Arc::new(tape_notifications::Unavailable),
            volume: None,
            player: Arc::new(tape_player::SimPlayerFactory),
            importer: None,
            native_links: None,
        }
    }
}

impl TapeAppConfig {
    /// Where imports write their copies before moving them into place: next
    /// to the app's files, on the same disk.
    pub(crate) fn import_scratch(&self) -> PathBuf {
        self.files_path.join("import")
    }

    /// Where outbound OS file drags stage temporary tagged exports: emptied on
    /// app startup.
    pub(crate) fn drag_export_scratch(&self) -> PathBuf {
        self.files_path.join("drag-export")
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
            files_path,
            db_path,
            sync: false,
            discovery: None,
            opens_on_home: false,
            rail_rows: 48,
            initial_window_rows: crate::MAX_ROWS,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TapeMode {
    Loading,
    Error,
    Onboarding,
    App,
}

/// Identifies one period of time spent in a single `TapeState`.
///
/// Every state transition (entering onboarding, entering the app with a library,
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
    /// The app is opening: nothing to show yet.
    Loading,
    Error(String),
    Onboarding(CommandView<OnboardingCommand, OnboardingView>),
    App(CommandView<AppCommand, AppView>),
}

#[derive(Clone)]
pub struct TapeApp {
    pub(crate) inner: Arc<TapeAppInner>,
}

pub(crate) struct TapeAppInner {
    pub(crate) config: TapeAppConfig,
    pub(crate) services: TapeAppServices,
    window_active: Arc<AtomicBool>,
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
    /// No state is installed any more.
    quitting: bool,
}

impl TapeAppInner {
    fn shutdown(&self) {
        let deadline = close_deadline();
        let current = {
            let mut transitions = self.transition.lock().unwrap_or_else(|e| e.into_inner());
            transitions.quitting = true;
            self.state.current()
        };
        // A transition closes the previous library before installing the
        // next: the current one is the only one left open.
        match current {
            TapeState::App(state) => {
                let device = state.device.clone();
                let finished = state.start_shutdown(&self.runtime, deadline);
                run_on_runtime(&self.runtime, deadline, async move {
                    let (shutdown_ok, ()) =
                        tokio::join!(wait_for_shutdown(finished), device.flush_settings());
                    shutdown_ok
                });
                if let Some(network) = &state.device.network {
                    network.peers.clear();
                    if let Some(discovery) = &network.discovery {
                        discovery.set_library(None, vec![]);
                    }
                }
            }
            TapeState::Onboarding(state) => {
                state.close();
                let device = state.device;
                run_on_runtime(&self.runtime, deadline, async move {
                    device.flush_settings().await;
                    true
                });
            }
            TapeState::Loading | TapeState::Error(_) => {}
        }
    }

    /// End a library's session by `deadline`: playback closed, its listens
    /// written, its tasks aborted. Its members are trusted no more.
    fn close(&self, state: &AppState, deadline: Instant) {
        let finished = state.start_shutdown(&self.runtime, deadline);
        run_on_runtime(&self.runtime, deadline, wait_for_shutdown(finished));
        if let Some(network) = &state.device.network {
            network.peers.clear();
            if let Some(discovery) = &network.discovery {
                discovery.set_library(None, vec![]);
            }
        }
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

/// The device exists only in the states that can use it.
#[derive(Clone)]
pub(crate) enum TapeState {
    /// The device and its library are being opened.
    Loading,
    /// Why the device or its library cannot be used.
    Error(String),
    Onboarding(OnboardingState),
    App(AppState),
}

impl TapeApp {
    pub fn open(config: TapeAppConfig) -> Result<Self, AppError> {
        Self::open_with_services(config, TapeAppServices::default())
    }

    /// Returns at once, in [`StateView::Loading`]. A task of the app's
    /// runtime then opens the device and its active library, and installs
    /// onboarding (no library), the library, or an error (a device database that
    /// cannot be opened): watch [`TapeApp::watch_session`]. Fails only when
    /// the runtime cannot be built.
    pub fn open_with_services(
        config: TapeAppConfig,
        services: TapeAppServices,
    ) -> Result<Self, AppError> {
        let runtime = Builder::new_multi_thread()
            .enable_all()
            .build()
            .map_err(|error| AppError::Failed(format!("failed to build tokio runtime: {error}")))?;
        let handle = runtime.handle().clone();
        let (commands, command_rx) = mpsc::unbounded_channel();
        let inner = Arc::new(TapeAppInner {
            config,
            services,
            window_active: Arc::default(),
            commands,
            state: RuntimeNode::named("tape.state", TapeState::Loading),
            session: watch::channel(Session {
                generation: 0,
                mode: TapeMode::Loading,
            })
            .0,
            transition: Mutex::new(Transitions::default()),
            runtime: handle.clone(),
            owned_runtime: Some(runtime),
        });
        handle.spawn(run_controller(Arc::downgrade(&inner), command_rx));
        handle.spawn(start(
            Arc::downgrade(&inner),
            inner.config.clone(),
            inner.services.clone(),
        ));
        Ok(Self { inner })
    }

    pub fn view_state(&self) -> StateView {
        let (session, state) = self.current_session_state();
        match state {
            TapeState::Loading => StateView::Loading,
            TapeState::Error(message) => StateView::Error(message),
            TapeState::Onboarding(onboarding) => StateView::Onboarding(
                onboarding
                    .to_command_view(self.command_sender(session, RuntimeCommand::Onboarding)),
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

    /// Report whether the desktop window is active for track-change notifications.
    pub fn set_window_active(&self, active: bool) {
        self.inner.window_active.store(active, Ordering::Relaxed);
    }

    /// Report whether the app is on screen. A device serves other devices
    /// (sync, pairing, files) only then: leaving the foreground closes the
    /// listening socket and withdraws the announcement, coming back
    /// listens on a new port, announces it and syncs at once. Starts in the
    /// foreground; a report during `Loading` or an error is lost. Runs on
    /// the app's runtime: any executor may await it.
    pub async fn set_foreground(&self, foreground: bool) {
        let mut resume = None;
        let device = match self.inner.state.current() {
            TapeState::Onboarding(state) => state.device,
            TapeState::App(state) => {
                if foreground {
                    resume = Some(state.remote.foreground.clone());
                } else {
                    state.remote.foreground.send_replace(false);
                    // Its code names a port that is about to close.
                    crate::devices::cancel_invitation(&state);
                }
                state.device.clone()
            }
            TapeState::Loading | TapeState::Error(_) => return,
        };
        let _ = self
            .inner
            .runtime
            .spawn(async move {
                if let Some(network) = &device.network {
                    network.set_foreground(foreground).await;
                }
                if let Some(resume) = resume {
                    resume.send_replace(true);
                }
            })
            .await;
    }

    pub fn mode(&self) -> TapeMode {
        self.inner.state.read(TapeState::mode)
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

    pub fn show_error(&self, message: impl Into<String>) {
        let _ = self.set_state(TapeState::Error(message.into()), None);
    }

    pub(crate) fn show_session_error(&self, session: Session, error: AppError) {
        let _ = self.set_state(TapeState::Error(error.to_string()), Some(session));
    }

    /// What `Download(scope)` would fetch, for a button or a warning. Reads
    /// only; an error outside a library. Runs on the app's runtime: any
    /// executor may await it.
    pub async fn plan_download(&self, scope: DownloadScope) -> AppResult<DownloadPlan> {
        let state = self.app_state()?;
        self.on_app_runtime(
            async move { crate::files::downloads::plan_download(&state, &scope).await },
        )
        .await
    }

    /// The catalog's estimate for confirming `DeleteFiles(scope)`, including
    /// the tracks whose audio no other member has.
    pub async fn plan_removal(&self, scope: DownloadScope) -> AppResult<RemovalPlan> {
        let state = self.app_state()?;
        self.on_app_runtime(
            async move { crate::files::cleanup::plan_removal(&state, &scope).await },
        )
        .await
    }

    /// The ids of the tracks of these albums and artists, collection after
    /// collection, each in its page's order: to edit them. Reads only.
    pub async fn collections_track_ids(
        &self,
        pages: Vec<crate::Page>,
    ) -> AppResult<Vec<tape_core::TrackId>> {
        let state = self.app_state()?;
        self.on_app_runtime(
            async move { crate::catalog::collections_track_ids(&state, &pages).await },
        )
        .await
    }

    /// What the library has on this device, by album, artist or tag, and the
    /// disk's space: to choose what to remove.
    pub async fn storage(&self, kind: CollectionKind) -> AppResult<StorageViewModel> {
        let state = self.app_state()?;
        self.on_app_runtime(async move { crate::files::downloads::storage(&state, kind).await })
            .await
    }

    /// Sends a telemetry ping once a library is open: at once, or when one
    /// opens (`crate::telemetry`). Returns at once; does nothing in a build
    /// not compiled to send it ([`crate::TELEMETRY_ENABLED`]) or when the
    /// device's settings turn telemetry off. A failure is only logged.
    pub fn send_telemetry(&self, kind: crate::PingKind, client: crate::TelemetryClient) {
        if !crate::TELEMETRY_ENABLED {
            return;
        }
        self.inner.runtime.spawn(crate::telemetry::send_when_open(
            Arc::downgrade(&self.inner),
            self.watch_session(),
            kind,
            client,
        ));
    }

    /// The startup ping the open library would send now, as indented JSON:
    /// to show the user, whether this build or the device's settings send
    /// it or not. Draws the device's telemetry id the first time.
    pub async fn telemetry_preview(&self, client: crate::TelemetryClient) -> AppResult<String> {
        let state = self.app_state()?;
        self.on_app_runtime(async move {
            let ping = crate::telemetry::ping(&state, crate::PingKind::Startup, client).await?;
            serde_json::to_string_pretty(&ping).map_err(|error| AppError::Failed(error.to_string()))
        })
        .await
    }

    /// Run an API call on Tape's runtime even when the caller uses a different executor.
    pub(crate) async fn on_app_runtime<T: Send + 'static>(
        &self,
        work: impl std::future::Future<Output = AppResult<T>> + Send + 'static,
    ) -> AppResult<T> {
        self.inner
            .runtime
            .spawn(work)
            .await
            .map_err(|error| AppError::Failed(error.to_string()))?
    }

    pub(crate) fn app_state(&self) -> AppResult<AppState> {
        match self.inner.state.current() {
            TapeState::App(state) => Ok(state),
            _ => Err(AppError::Stale("no library is open")),
        }
    }

    /// Open `library` on `device`: the library's state is installed once its
    /// first views are computed, then its session's tasks start.
    pub(crate) async fn enter_app_async(
        &self,
        device: Arc<Device>,
        library: Library,
    ) -> Result<(), AppError> {
        self.enter_app_for_session(self.session(), device, library)
            .await
    }

    pub(crate) async fn enter_app_for_session(
        &self,
        expected: Session,
        device: Arc<Device>,
        library: Library,
    ) -> Result<(), AppError> {
        log::info!(
            "entering app mode library_id={} name={} db={}",
            library.info.id,
            library.info.name,
            library.info.db_path.display()
        );
        // The platform's player is made when something is first played or
        // queued.
        let tracklist =
            tape_player::Tracklist::open(library.info.db_path.with_file_name("tracklist.db"))
                .map_err(|e| AppError::Failed(format!("open tracklist: {e}")))?;
        let playback = tape_player::Playback::with_tracklist(
            self.inner.services.player.clone(),
            Arc::new(crate::playback::source::LibraryTracks {
                library: library.clone(),
                settings: device.settings.clone(),
            }),
            tracklist,
        );
        let changes = crate::files::downloads::open_downloading(
            &library,
            &device.row_changes,
            &device.pending_downloads,
        )
        .await;
        let notifications = crate::notifications::AppNotifications::new(
            self.inner.services.notifications.clone(),
            device.settings.clone(),
            self.inner.window_active.clone(),
        );
        // Compute the first catalog view before publishing the session.
        let settings = device.settings.current();
        let request = if self.inner.config.opens_on_home {
            crate::RequestType::Home
        } else {
            crate::RequestType::FullLibrary(settings.all_music_group_by)
        };
        let shown = crate::catalog::shown(&settings, request);
        let state = AppState::new(
            library,
            playback,
            device,
            notifications,
            shown,
            &self.inner.config,
            self.inner.services.volume.clone(),
        );
        let (computed, name, initial_last_synced) = tokio::join!(
            crate::projection::compute_library(&state),
            crate::devices::refresh_name(&state),
            state
                .device
                .store
                .peer_last_synced(&state.library.info.library_id),
        );
        computed
            .map_err(|error| AppError::Failed(format!("failed to load the library: {error}")))?;
        if let Err(error) = name {
            log::warn!("cannot refresh device name: {error}");
            state.publish_last_error(error);
            refresh_members(&state).await;
        }
        state.publish_sync(crate::devices::sync::initial_device_sync(
            &initial_last_synced,
        ));
        crate::files::auto_download::start(&state, &self.inner.runtime);
        let Some(session) = self.set_state(TapeState::App(state.clone()), Some(expected)) else {
            state.auto_download.stop().await;
            return Err(AppError::Stale("the library-opening session ended"));
        };
        let notification_state = state.clone();
        state.spawn_session_task(&self.inner.runtime, async move {
            notification_state.notifications.run().await;
        });
        state.start_command_workers(&self.inner.runtime);
        state.start_playback(&self.inner.runtime, self.inner.services.importer.clone());
        state.start_projections(&self.inner.runtime);
        start_library_sync(
            &state,
            &self.inner.runtime,
            self.command_sender(session, RuntimeCommand::App),
            initial_last_synced,
        );
        crate::files::downloads::start_marks(&state, changes, &self.inner.runtime);
        crate::files::downloads::start_downloads(&state, &self.inner.runtime);
        crate::files::arrivals::start_arrivals(&state, &self.inner.runtime);
        let imports = self.inner.services.importer.clone().map(|importer| {
            Arc::new(crate::files::imports::ImportService {
                importer,
                scratch: self.inner.config.import_scratch(),
            })
        });
        crate::files::imports::start_imports(&state, imports, &self.inner.runtime);
        Ok(())
    }

    /// End playback and drain its catalog writes before quitting. Repeated
    /// calls are harmless. Bounded by the three-second close deadline; no new
    /// library session can be installed after quitting begins.
    pub fn shutdown(&self) {
        self.inner.shutdown();
    }

    pub(crate) fn enter_onboarding(&self, device: Arc<Device>) {
        log::info!("entering onboarding mode");
        let _ = self.set_state(TapeState::Onboarding(OnboardingState::new(device)), None);
    }

    /// Stop the world: an open library is closed completely before `state`
    /// is installed, so two sessions never run at once. Closing waits for
    /// the drain, then for the tasks to be aborted, within the close
    /// deadline. Past it, the transition goes on anyway: a task that ignores
    /// abort (blocking work) may outlive its session, but it holds only its
    /// own library, since the device's services keep nothing of a session;
    /// it cannot reach the next one.
    fn set_state(&self, state: TapeState, expected: Option<Session>) -> Option<Session> {
        let deadline = close_deadline();
        loop {
            let transitions = self
                .inner
                .transition
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            if transitions.quitting || expected.is_some_and(|session| session != self.session()) {
                return None;
            }
            // Closed without the lock, which readers of the state take. A
            // state installed meanwhile by another transition is closed in
            // turn.
            let previous = self.inner.state.current();
            if let TapeState::App(previous) = &previous
                && !previous.shutdown_finished()
                && Instant::now() < deadline
            {
                drop(transitions);
                self.inner.close(previous, deadline);
                continue;
            }
            let session = Session {
                generation: self.inner.session.borrow().generation + 1,
                mode: state.mode(),
            };
            log::info!(
                "publishing app state mode={:?} generation={}",
                session.mode,
                session.generation
            );
            if let TapeState::Onboarding(previous) = previous {
                previous.close();
            }
            self.inner.state.replace(state);
            self.inner.session.send_replace(session);
            return Some(session);
        }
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

/// Open the device and its library, then leave `Loading`. Holds the app only
/// to install the state: an app dropped meanwhile is not kept alive, and
/// one quitting installs nothing (`set_state`).
async fn start(app: Weak<TapeAppInner>, config: TapeAppConfig, services: TapeAppServices) {
    let opened = load(&config, &services).await;
    let Some(inner) = app.upgrade() else {
        return;
    };
    let app = TapeApp { inner };
    // Entering a library at startup goes through exactly the same path as
    // entering one later (after creating a library).
    let entered = match opened {
        Ok((device, None)) => {
            app.enter_onboarding(device);
            Ok(())
        }
        Ok((device, Some(library))) => app.enter_app_async(device, library).await,
        Err(error) => Err(error),
    };
    if let Err(error) = entered {
        log::error!("cannot open the app: {error}");
        app.show_error(error.to_string());
    }
}

/// The device, and its active library if it has one that opens.
async fn load(
    config: &TapeAppConfig,
    services: &TapeAppServices,
) -> AppResult<(Arc<Device>, Option<Library>)> {
    // Left over from the last run: imports, and pictures made for an edit.
    crate::files::imports::empty_scratch(&config.import_scratch());
    if services.importer.is_some() {
        crate::files::imports::empty_scratch(&config.drag_export_scratch());
    }
    let device = Arc::new(Device::open(config, services).await?);
    let active = device
        .store
        .active_library()
        .await
        .map_err(|error| AppError::Failed(format!("failed to read active library: {error}")))?;
    let library = match active {
        None => {
            log::info!("no active library configured; entering onboarding");
            None
        }
        Some(info) => {
            log::info!(
                "opening active library id={} name={} db={}",
                info.id,
                info.name,
                info.db_path.display()
            );
            // A library that cannot be opened (an interrupted pairing, a
            // damaged file) must not keep the app from starting: create or
            // join one again.
            Library::open(
                info,
                services.library_storage.clone(),
                device.store.files.clone(),
            )
            .await
            .inspect_err(|error| {
                log::warn!("cannot open the active library ({error}); entering onboarding");
            })
            .ok()
        }
    };
    Ok((device, library))
}

struct UnavailableLibraryStorageService;

impl LibraryStorageService for UnavailableLibraryStorageService {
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
    pub(crate) fn report_error(&self, error: AppError) {
        match self {
            Self::App(state) => state.publish_last_error(error),
            Self::Onboarding(state) => state.publish_last_error(error),
            Self::Loading | Self::Error(_) => {}
        }
    }

    pub(crate) fn mode(&self) -> TapeMode {
        match self {
            Self::Loading => TapeMode::Loading,
            Self::Error(_) => TapeMode::Error,
            Self::Onboarding(_) => TapeMode::Onboarding,
            Self::App(_) => TapeMode::App,
        }
    }
}

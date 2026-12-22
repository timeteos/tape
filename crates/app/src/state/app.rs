use crate::device::Device;
use crate::playback::PlaybackRequest;
use crate::runtime::{RuntimeNode, SessionTasks, bounded_drain};
use crate::state::catalog_state::CatalogState;
use crate::{
    AppCommand, CatalogViewModel, CommandSender, CommandView, Detail, DeviceSyncViewModel,
    DeviceViewModel, DownloadsViewModel, FileCommand, Library, LibraryInfoViewModel, Navigation,
    PlayerViewModel, SearchPaletteViewModel, StatusViewModel, TagsViewModel, TrackTagsViewModel,
    TracklistViewModel, ViewNode,
};
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use tokio::runtime::Handle;
use tokio::sync::{mpsc, watch};

#[derive(Clone)]
pub struct AppView {
    pub remote: ViewNode<crate::RemoteView>,
    pub settings: ViewNode<crate::DeviceSettings>,
    pub listening_stats: ViewNode<crate::ListeningStatsViewModel>,
    /// A duel and the Elo ranking, read on request.
    pub ranking: ViewNode<crate::RankingViewModel>,
    pub player: ViewNode<Option<PlayerViewModel>>,
    pub catalog: ViewNode<CatalogViewModel>,
    /// The stacks and the one shown (ADR 0016).
    pub navigation: ViewNode<Navigation>,
    /// The album or artist on top of the stack shown, once loaded.
    pub detail: ViewNode<Option<Detail>>,
    pub tracklist: ViewNode<TracklistViewModel>,
    pub search_palette: ViewNode<SearchPaletteViewModel>,
    pub tags: ViewNode<TagsViewModel>,
    pub track_tags: ViewNode<TrackTagsViewModel>,
    pub status: ViewNode<StatusViewModel>,
    pub library_info: ViewNode<LibraryInfoViewModel>,
    pub downloads: ViewNode<DownloadsViewModel>,
}

/// Cloning the active state shares the same library session with its workers.
#[derive(Clone)]
pub(crate) struct AppState(Arc<LibrarySession>);

impl std::ops::Deref for AppState {
    type Target = LibrarySession;

    fn deref(&self) -> &LibrarySession {
        &self.0
    }
}

pub(crate) struct LibrarySession {
    pub(crate) remote: crate::remote::Remote,
    pub(crate) volume: Option<Arc<dyn crate::VolumeControl>>,
    pub(crate) listening_stats: RuntimeNode<crate::ListeningStatsViewModel>,
    pub(crate) ranking: RuntimeNode<crate::RankingViewModel>,
    /// Recent duels, upcoming prefetched pairs and cached waveforms.
    pub(crate) duels: crate::ranking::DuelState,
    pub(crate) duel_preview: crate::ranking::preview::DuelPreview,
    /// The importer, once the imports start: it decodes the duels' tracks
    /// for their waveforms. Never set on a device without one.
    pub(crate) decoder: std::sync::OnceLock<Arc<dyn crate::files::importer::Importer>>,
    pub(crate) library: Library,
    pub(crate) playback: tape_player::Playback,
    pub(crate) tracklist_versions: crate::version::VersionMap<crate::Tracklist>,
    pub(crate) player_versions: crate::version::VersionMap<crate::Player>,
    pub(crate) tracklist_page: watch::Sender<Option<usize>>,
    pub(crate) play_confirmation: Mutex<crate::playback::PlayConfirmation>,
    pub(crate) notifications: crate::notifications::AppNotifications,
    /// `TapeAppConfig::rail_rows`.
    pub(crate) rail_rows: usize,
    /// What the catalog should show. Source of truth for the catalog query
    /// and the tag selection; never exposed directly to frontends.
    catalog_state: Mutex<CatalogState>,
    pub(crate) player: RuntimeNode<Option<PlayerViewModel>>,
    pub(crate) catalog: RuntimeNode<CatalogViewModel>,
    navigation: RuntimeNode<Navigation>,
    pub(crate) detail: RuntimeNode<Option<Detail>>,
    pub(crate) tracklist: RuntimeNode<TracklistViewModel>,
    pub(crate) search_palette: RuntimeNode<SearchPaletteViewModel>,
    pub(crate) tags: RuntimeNode<TagsViewModel>,
    pub(crate) track_tags: RuntimeNode<TrackTagsViewModel>,
    status: RuntimeNode<StatusViewModel>,
    pub(crate) library_info: RuntimeNode<LibraryInfoViewModel>,
    downloads: RuntimeNode<DownloadsViewModel>,
    pub(crate) session_tasks: Arc<SessionTasks>,
    /// Whether the accounting writer ended. True until playback starts, so
    /// a state whose tasks never started shuts down at once.
    accounting_done: watch::Sender<bool>,
    /// The device the library is open on.
    pub(crate) device: Arc<Device>,
    pub(crate) sharing: crate::files::sharing::Sharing,
    /// The imports asked for in this session.
    pub(crate) imports: crate::files::imports::ImportQueue,
    /// The files arrived that the other devices are not told of yet.
    pub(crate) arrivals: crate::files::arrivals::Arrivals,
    /// What tells the catalog, tags and search views to be computed again.
    projections: crate::projection::Projections,
    pub(crate) tag_images: Mutex<HashMap<tape_core::TagId, tape_core::BlobId>>,
    /// Per-tag track count and listing totals computed alongside `tags` refresh.
    pub(crate) tag_summaries: Mutex<HashMap<tape_core::TagId, (usize, crate::ListingTotals)>>,
    pub(crate) auto_download: crate::files::auto_download::AutomaticDownloads,
    /// True once leaving has forgotten the library: guards persisting
    /// `peer_last_synced` so a late sync task cannot recreate deleted rows.
    pub(crate) sync_forgotten: tokio::sync::Mutex<bool>,
    /// The commands of the playback and files owners, run one by one in the
    /// order queued by a worker task each. The receivers wait here until
    /// the session's tasks start (`start_command_workers`).
    playback_commands: mpsc::UnboundedSender<PlaybackRequest>,
    playback_inbox: Inbox<PlaybackRequest>,
    file_commands: mpsc::UnboundedSender<FileCommand>,
    file_inbox: Inbox<FileCommand>,
}

type Inbox<C> = Mutex<Option<mpsc::UnboundedReceiver<C>>>;

impl AppState {
    /// With empty views: the catalog and tags views are the projections'
    /// (`crate::projection`) to compute.
    pub(crate) fn new(
        active_library: Library,
        playback: tape_player::Playback,
        device: Arc<Device>,
        notifications: crate::notifications::AppNotifications,
        shown: crate::state::catalog_state::Shown,
        config: &crate::TapeAppConfig,
        volume: Option<Arc<dyn crate::VolumeControl>>,
    ) -> Self {
        let mut catalog_state = CatalogState::with_window_len(config.initial_window_rows);
        catalog_state.show(shown, false);
        let navigation = catalog_state.navigation.clone();
        let library_info = LibraryInfoViewModel {
            device_name: device.name.current(),
            device_id: crate::tape::device_text(active_library.device_id()),
            library_id: active_library.info.library_id.clone(),
            library_name: active_library.info.name.clone(),
            database_path: active_library.info.db_path.clone(),
            ..LibraryInfoViewModel::default()
        };

        let duel_preview = crate::ranking::preview::DuelPreview::new(playback.players());
        let (playback_commands, playback_receiver) = mpsc::unbounded_channel();
        let (file_commands, file_receiver) = mpsc::unbounded_channel();
        Self(Arc::new(LibrarySession {
            volume,
            remote: Default::default(),
            playback_commands,
            playback_inbox: Mutex::new(Some(playback_receiver)),
            file_commands,
            file_inbox: Mutex::new(Some(file_receiver)),
            library: active_library,
            playback,
            tracklist_versions: crate::version::VersionMap::default(),
            player_versions: crate::version::VersionMap::default(),
            play_confirmation: Default::default(),
            tracklist_page: watch::channel(None).0,
            catalog_state: Mutex::new(catalog_state),
            player: RuntimeNode::named("app.player", None),
            catalog: RuntimeNode::named("app.catalog", CatalogViewModel::default()),
            navigation: RuntimeNode::named("app.navigation", navigation),
            detail: RuntimeNode::named("app.detail", None),
            tracklist: RuntimeNode::named("app.tracklist", TracklistViewModel::default()),
            search_palette: RuntimeNode::named(
                "app.search_palette",
                SearchPaletteViewModel::default(),
            ),
            tags: RuntimeNode::named("app.tags", TagsViewModel::default()),
            track_tags: RuntimeNode::named("app.track_tags", TrackTagsViewModel::default()),
            status: RuntimeNode::named("app.status", StatusViewModel::default()),
            notifications,
            rail_rows: config.rail_rows,
            library_info: RuntimeNode::named("app.library_info", library_info),
            listening_stats: RuntimeNode::named(
                "app.listening_stats",
                crate::ListeningStatsViewModel::default(),
            ),
            ranking: RuntimeNode::named("app.ranking", crate::RankingViewModel::default()),
            duels: Default::default(),
            duel_preview,
            decoder: std::sync::OnceLock::new(),
            downloads: RuntimeNode::named("app.downloads", DownloadsViewModel::default()),
            session_tasks: Arc::new(SessionTasks::default()),
            accounting_done: watch::channel(true).0,
            device,
            sharing: Default::default(),
            imports: Default::default(),
            arrivals: Default::default(),
            projections: Default::default(),
            tag_images: Default::default(),
            tag_summaries: Default::default(),
            auto_download: Default::default(),
            sync_forgotten: tokio::sync::Mutex::new(false),
        }))
    }

    /// Put a playback command in the playback worker's queue; it does not wait.
    pub(crate) fn queue_playback(&self, command: PlaybackRequest) {
        // Fails only once the session is closing: nothing is left to run it.
        let _ = self.playback_commands.send(command);
    }

    /// Put a file command in the files worker's queue; it does not wait.
    pub(crate) fn queue_files(&self, command: FileCommand) {
        let _ = self.file_commands.send(command);
    }

    /// Start the two workers: each takes its owner's commands one by one,
    /// in the order queued, so a slow command holds only its own owner's
    /// later commands, not the controller.
    pub(crate) fn start_command_workers(&self, runtime: &Handle) {
        self.spawn_worker(runtime, &self.playback_inbox, |state, command| async move {
            let _guard = state.remote.commands.lock().await;
            crate::playback::handle(&state, command).await
        });
        self.spawn_worker(runtime, &self.file_inbox, |state, command| async move {
            crate::files::handle(&state, command).await
        });
    }

    fn spawn_worker<C, Fut>(
        &self,
        runtime: &Handle,
        inbox: &Inbox<C>,
        handle: impl Fn(AppState, C) -> Fut + Send + 'static,
    ) where
        C: Send + 'static,
        Fut: std::future::Future<Output = crate::AppResult<()>> + Send,
    {
        let receiver = inbox
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .take();
        let Some(mut commands) = receiver else {
            return;
        };
        let state = self.clone();
        self.spawn_session_task(runtime, async move {
            while let Some(command) = commands.recv().await {
                if let Err(error) = handle(state.clone(), command).await {
                    log::warn!("command failed: {error}");
                    state.publish_last_error(error);
                }
            }
        });
    }

    /// One task publishes the player and tracklist views from the state,
    /// one reads the events for accounting, one writes the listens, one
    /// shows problems. The writer's completion is waited for on shutdown.
    pub(crate) fn start_playback(
        &self,
        runtime: &Handle,
        importer: Option<Arc<dyn crate::files::importer::Importer>>,
    ) {
        crate::remote::start(self, runtime);
        let (writes, receiver) = mpsc::unbounded_channel();
        self.accounting_done.send_replace(false);
        let writer_done = self.accounting_done.clone();
        let writer_state = self.clone();
        self.spawn_session_task(runtime, async move {
            crate::playback::accounting::write_accounting(receiver, |item| {
                crate::playback::accounting::write_one(&writer_state, item)
            })
            .await;
            writer_done.send_replace(true);
        });
        let states = self.playback.state();
        self.spawn_session_task(
            runtime,
            crate::playback::accounting::account_loop(
                self.playback.events(),
                states.clone(),
                writes,
                std::time::Instant::now,
            ),
        );
        let problems_state = self.clone();
        self.spawn_session_task(
            runtime,
            crate::playback::problems_loop(problems_state, self.playback.events()),
        );
        let publisher_state = self.clone();
        self.spawn_session_task(
            runtime,
            crate::playback::publish_loop(publisher_state, states, importer),
        );
    }

    /// Stop the long-lived tasks owned by this session. Called when the app
    /// transitions away from this state. Closes playback, then waits for
    /// accounting to flush and writes what arrived (an import's tracks among
    /// them), within the deadline.
    pub(crate) fn start_shutdown(
        &self,
        runtime: &Handle,
        deadline: std::time::Instant,
    ) -> tokio::sync::watch::Receiver<bool> {
        let state = self.clone();
        let mut done = self.accounting_done.subscribe();
        self.session_tasks.start_shutdown(runtime, async move {
            crate::ranking::preview::close(&state).await;
            state.playback.close().await;
            bounded_drain(deadline, async {
                let accounted = match done.wait_for(|done| *done).await {
                    Ok(_) => true,
                    Err(_) => {
                        log::warn!("accounting writer was cancelled before its drain completed");
                        false
                    }
                };
                let arrived = match state.arrivals.write(&state).await {
                    Ok(()) => true,
                    Err(error) => {
                        log::warn!("cannot record the files arrived: {error}");
                        false
                    }
                };
                accounted && arrived
            })
            .await
        })
    }

    pub(crate) fn shutdown_finished(&self) -> bool {
        self.session_tasks.is_finished()
    }

    pub(crate) fn to_view(&self) -> AppView {
        AppView {
            settings: self.device.settings.view_node(),
            remote: self.remote.view.view_node(),
            player: self.player.view_node(),
            catalog: self.catalog.view_node(),
            navigation: self.navigation.view_node(),
            detail: self.detail.view_node(),
            tracklist: self.tracklist.view_node(),
            search_palette: self.search_palette.view_node(),
            tags: self.tags.view_node(),
            track_tags: self.track_tags.view_node(),
            status: self.status.view_node(),
            library_info: self.library_info.view_node(),
            listening_stats: self.listening_stats.view_node(),
            ranking: self.ranking.view_node(),
            downloads: self.downloads.view_node(),
        }
    }

    pub(crate) fn to_command_view(
        &self,
        commands: CommandSender<AppCommand>,
    ) -> CommandView<AppCommand, AppView> {
        CommandView {
            commands,
            views: self.to_view(),
        }
    }

    pub(crate) fn status(&self) -> StatusViewModel {
        self.status.current()
    }

    pub(crate) fn update_status(&self, update: impl FnOnce(&mut StatusViewModel)) {
        self.status.update(update);
    }

    /// A failure: `last_error`, and a new notice.
    pub(crate) fn publish_last_error(&self, error: crate::AppError) {
        self.status.update(|status| {
            status.notice = Some(next_notice(status, error.to_string(), false));
            status.last_error = Some(error);
        });
    }

    /// Something went through, with a caveat: a new notice.
    pub(crate) fn publish_warning(&self, text: String) {
        self.status
            .update(|status| status.notice = Some(next_notice(status, text, true)));
    }

    /// Run a task for as long as this session lives.
    pub(crate) fn spawn_session_task<F>(&self, runtime: &Handle, future: F)
    where
        F: std::future::Future<Output = ()> + Send + 'static,
    {
        self.session_tasks.spawn(runtime, future);
    }

    pub(crate) fn publish_devices(&self, devices: Vec<DeviceViewModel>) {
        self.library_info.update(|info| {
            if let Some(own) = devices.iter().find(|device| device.id == info.device_id) {
                info.device_name = own.name.clone();
            }
            // Keep what is known of syncing with each.
            // By peer: a device paired twice concurrently has two rows,
            // one status.
            let known: HashMap<String, DeviceSyncViewModel> = info
                .devices
                .drain(..)
                .map(|device| (device.peer, device.sync))
                .collect();
            info.devices = devices
                .into_iter()
                .map(|mut device| {
                    device.sync = known.get(&device.peer).cloned().unwrap_or_default();
                    device
                })
                .collect();
            sort_devices(&mut info.devices);
        });
    }

    /// Where syncing stands with each device, by peer id.
    pub(crate) fn publish_sync(&self, sync: HashMap<String, DeviceSyncViewModel>) {
        self.library_info.update(|info| {
            for device in &mut info.devices {
                if !device.this_device
                    && let Some(status) = sync.get(&device.peer).cloned()
                {
                    device.sync = status;
                }
            }
            sort_devices(&mut info.devices);
        });
    }

    pub(crate) fn active_peer_ids(&self) -> HashSet<String> {
        self.library_info.read(|info| {
            info.devices
                .iter()
                .filter(|device| !device.this_device)
                .map(|device| device.peer.clone())
                .collect()
        })
    }

    pub(crate) fn publish_syncing(&self, syncing: bool) {
        self.library_info.update(|info| {
            info.syncing = syncing;
        });
    }

    /// A network or transfer error, naming devices as the user knows them
    /// rather than by their peer id.
    pub(crate) fn with_device_names(&self, reason: &str) -> String {
        let mut named = reason.to_owned();
        for device in &self.library_info.current().devices {
            named = named
                .replace(&format!("peer {}", device.peer), &device.name)
                .replace(&device.peer, &device.name);
        }
        named
    }

    pub(crate) fn publish_downloads(&self, update: impl FnOnce(&mut DownloadsViewModel)) {
        self.downloads.update(update);
    }

    pub(crate) fn publish_invitation(&self, code: Option<String>, message: Option<String>) {
        self.library_info.update(|info| {
            info.invitation_code = code;
            if message.is_some() {
                info.devices_message = message;
            }
        });
    }

    /// Drop the guard before awaiting or calling another method that locks the catalog state.
    fn catalog_state(&self) -> std::sync::MutexGuard<'_, CatalogState> {
        self.catalog_state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The closure runs under the catalog lock and must not reacquire it.
    pub(crate) fn read_catalog_state<T>(&self, read: impl FnOnce(&CatalogState) -> T) -> T {
        read(&self.catalog_state())
    }

    /// Change what the catalog shows; its view follows.
    pub(crate) fn update_catalog_state<T>(&self, f: impl FnOnce(&mut CatalogState) -> T) -> T {
        let mut catalog = self.catalog_state();
        let result = f(&mut catalog);
        self.navigation.publish(catalog.navigation.clone());
        drop(catalog);
        self.projections.query_changed();
        result
    }

    /// The library's tracks or tags changed:
    /// the tags and catalog views are computed again.
    pub(crate) fn data_changed(&self) {
        self.projections.data_changed();
    }

    pub(crate) fn files_changed(&self) {
        self.projections.files_changed();
    }

    /// A play intent, a listen or a duel was recorded: Home and track
    /// listings show them.
    pub(crate) fn track_stats_changed(&self) {
        let state = self.catalog_state();
        if state.shows_home() || state.shows_tracks() {
            self.projections.track_stats_changed();
        }
    }

    /// Ask for a run of the automatic downloads (`files::auto_download`):
    /// asks made while one waits or runs share one more run.
    pub(crate) fn auto_download_wanted(&self) {
        self.auto_download.wanted.notify_one();
    }

    pub(crate) fn projections(&self) -> &crate::projection::Projections {
        &self.projections
    }

    /// Start the tasks that keep the catalog, tags and search views current.
    pub(crate) fn start_projections(&self, runtime: &Handle) {
        self.spawn_session_task(runtime, crate::projection::library(self.clone()));
        self.spawn_session_task(runtime, crate::projection::search(self.clone()));
        #[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
        self.spawn_session_task(runtime, crate::files::watch::watch_files(self.clone()));
    }

    /// Publish the catalog, the detail and the navigation computed for
    /// `computed_for`, unless the catalog state has changed since.
    ///
    /// The check and the publish happen under the catalog state's lock,
    /// so a newer state cannot be installed in between: the view shown is
    /// always one computed for the state shown with it. `resolved` is
    /// `computed_for` with the top of the stack resolved (entries removed,
    /// an album followed) and the listing following; it becomes the state.
    /// Returns it. A detail of `Some(None)` clears the detail.
    pub(crate) fn publish_catalog_for(
        &self,
        computed_for: CatalogState,
        resolved: CatalogState,
        view: Option<CatalogViewModel>,
        detail: Option<Option<Detail>>,
    ) -> Option<CatalogState> {
        let mut current = self.catalog_state();
        if *current != computed_for {
            log::debug!("discarding catalog view computed for an outdated query");
            return None;
        }
        if let Some(view) = view {
            self.catalog.publish(view);
            self.tags.update(|tags| {
                tags.request = resolved.library.request();
                tags.local_only = resolved.library.local_only;
            });
        }
        if let Some(detail) = detail {
            self.detail.publish(detail);
        }
        self.navigation.publish(resolved.navigation.clone());
        current.clone_from(&resolved);
        Some(resolved)
    }

    pub(crate) fn publish_player(&self, player: Option<PlayerViewModel>) {
        self.notifications.player(player.as_ref());
        self.player.publish(player);
    }
}

/// This device first, then the others from the most recently synced; those
/// never synced last, in the catalog's order.
pub(crate) fn sort_devices(devices: &mut [DeviceViewModel]) {
    devices.sort_by_key(|device| {
        (
            !device.this_device,
            std::cmp::Reverse(device.sync.last_synced_at_ms),
        )
    });
}

/// The notice after the one `status` has.
fn next_notice(status: &StatusViewModel, text: String, warning: bool) -> crate::Notice {
    crate::Notice {
        id: status.notice.as_ref().map_or(1, |notice| notice.id + 1),
        text,
        warning,
    }
}

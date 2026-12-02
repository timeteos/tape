use crate::device::Device;
use crate::playback::PlaybackRequest;
use crate::runtime::{RuntimeNode, SessionTasks, bounded_drain};
use crate::state::catalog_state::CatalogState;
use crate::{
    AppCommand, CatalogViewModel, CommandSender, CommandView, DeviceSyncViewModel, DeviceViewModel,
    DownloadsViewModel, FileCommand, Library, LibraryInfoViewModel, PanelViewModel,
    PlayerViewModel, SearchPaletteViewModel, StatusViewModel, TagsViewModel, TrackTagsViewModel,
    TracklistViewModel, ViewNode,
};
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use tokio::runtime::Handle;
use tokio::sync::{mpsc, watch};

#[derive(Clone)]
pub struct AppView {
    pub settings: ViewNode<crate::DeviceSettings>,
    pub listening_stats: ViewNode<crate::ListeningStatsViewModel>,
    pub player: ViewNode<Option<PlayerViewModel>>,
    pub catalog: ViewNode<CatalogViewModel>,
    /// The album or artist open beside the listing.
    pub panel: ViewNode<Option<PanelViewModel>>,
    pub tracklist: ViewNode<TracklistViewModel>,
    pub search_palette: ViewNode<SearchPaletteViewModel>,
    pub tags: ViewNode<TagsViewModel>,
    pub track_tags: ViewNode<TrackTagsViewModel>,
    pub status: ViewNode<StatusViewModel>,
    pub library_info: ViewNode<LibraryInfoViewModel>,
    pub downloads: ViewNode<DownloadsViewModel>,
}

#[derive(Clone)]
pub(crate) struct AppState {
    pub(crate) listening_stats: RuntimeNode<crate::ListeningStatsViewModel>,
    pub(crate) library: Library,
    pub(crate) playback: tape_player::Playback,
    pub(crate) tracklist_versions: crate::version::VersionMap<crate::Tracklist>,
    pub(crate) player_versions: crate::version::VersionMap<crate::Player>,
    pub(crate) tracklist_page: watch::Sender<Option<usize>>,
    pub(crate) play_confirmation: Arc<Mutex<crate::playback::PlayConfirmation>>,
    pub(crate) notifications: Arc<crate::notifications::AppNotifications>,
    /// What the catalog should show. Source of truth for the catalog query
    /// and the tag selection; never exposed directly to frontends.
    pub(crate) catalog_state: RuntimeNode<CatalogState>,
    player: RuntimeNode<Option<PlayerViewModel>>,
    pub(crate) catalog: RuntimeNode<CatalogViewModel>,
    pub(crate) panel: RuntimeNode<Option<PanelViewModel>>,
    pub(crate) tracklist: RuntimeNode<TracklistViewModel>,
    pub(crate) search_palette: RuntimeNode<SearchPaletteViewModel>,
    pub(crate) tags: RuntimeNode<TagsViewModel>,
    pub(crate) track_tags: RuntimeNode<TrackTagsViewModel>,
    status: RuntimeNode<StatusViewModel>,
    library_info: RuntimeNode<LibraryInfoViewModel>,
    downloads: RuntimeNode<DownloadsViewModel>,
    pub(crate) session_tasks: Arc<SessionTasks>,
    /// Whether the accounting writer ended. True until playback starts, so
    /// a state whose tasks never started shuts down at once.
    accounting_done: watch::Sender<bool>,
    /// The device the library is open on.
    pub(crate) device: Arc<Device>,
    /// The imports asked for in this session.
    pub(crate) imports: Arc<crate::files::imports::ImportQueue>,
    /// What tells the catalog, tags and search views to be computed again.
    projections: Arc<crate::projection::Projections>,
    pub(crate) tag_images: Arc<Mutex<HashMap<tape_core::TagId, tape_core::BlobId>>>,
    pub(crate) auto_download: Arc<crate::files::auto_download::AutomaticDownloads>,
    /// True once leaving has forgotten the library: guards persisting
    /// `peer_last_synced` so a late sync task cannot recreate deleted rows.
    pub(crate) sync_forgotten: Arc<tokio::sync::Mutex<bool>>,
    /// The commands of the playback and files owners, run one by one in the
    /// order queued by a worker task each. The receivers wait here until
    /// the session's tasks start (`start_command_workers`).
    playback_commands: mpsc::UnboundedSender<PlaybackRequest>,
    playback_inbox: Inbox<PlaybackRequest>,
    file_commands: mpsc::UnboundedSender<FileCommand>,
    file_inbox: Inbox<FileCommand>,
}

type Inbox<C> = Arc<Mutex<Option<mpsc::UnboundedReceiver<C>>>>;

impl AppState {
    /// With empty views: the catalog and tags views are the projections'
    /// (`crate::projection`) to compute.
    pub(crate) fn new(
        active_library: Library,
        playback: tape_player::Playback,
        device: Arc<Device>,
        notifications: Arc<crate::notifications::AppNotifications>,
    ) -> Self {
        let library_info = LibraryInfoViewModel {
            device_name: device.name.current(),
            device_id: crate::tape::device_text(active_library.device_id()),
            library_id: active_library.info.library_id.clone(),
            library_name: active_library.info.name.clone(),
            database_path: active_library.info.db_path.clone(),
            ..LibraryInfoViewModel::default()
        };

        let (playback_commands, playback_receiver) = mpsc::unbounded_channel();
        let (file_commands, file_receiver) = mpsc::unbounded_channel();
        Self {
            playback_commands,
            playback_inbox: Arc::new(Mutex::new(Some(playback_receiver))),
            file_commands,
            file_inbox: Arc::new(Mutex::new(Some(file_receiver))),
            library: active_library,
            playback,
            tracklist_versions: crate::version::VersionMap::default(),
            player_versions: crate::version::VersionMap::default(),
            play_confirmation: Arc::default(),
            tracklist_page: watch::channel(None).0,
            catalog_state: RuntimeNode::named("app.catalog_state", CatalogState::default()),
            player: RuntimeNode::named("app.player", None),
            catalog: RuntimeNode::named("app.catalog", CatalogViewModel::default()),
            panel: RuntimeNode::named("app.panel", None),
            tracklist: RuntimeNode::named("app.tracklist", TracklistViewModel::default()),
            search_palette: RuntimeNode::named(
                "app.search_palette",
                SearchPaletteViewModel::default(),
            ),
            tags: RuntimeNode::named("app.tags", TagsViewModel::default()),
            track_tags: RuntimeNode::named("app.track_tags", TrackTagsViewModel::default()),
            status: RuntimeNode::named("app.status", StatusViewModel::default()),
            notifications,
            library_info: RuntimeNode::named("app.library_info", library_info),
            listening_stats: RuntimeNode::named(
                "app.listening_stats",
                crate::ListeningStatsViewModel::default(),
            ),
            downloads: RuntimeNode::named("app.downloads", DownloadsViewModel::default()),
            session_tasks: Arc::new(SessionTasks::default()),
            accounting_done: watch::channel(true).0,
            device,
            imports: Arc::default(),
            projections: Arc::default(),
            tag_images: Arc::default(),
            auto_download: Arc::default(),
            sync_forgotten: Arc::new(tokio::sync::Mutex::new(false)),
        }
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
    /// accounting to flush, within the deadline.
    pub(crate) fn start_shutdown(
        &self,
        runtime: &Handle,
        deadline: std::time::Instant,
    ) -> tokio::sync::watch::Receiver<bool> {
        let playback = self.playback.clone();
        let mut done = self.accounting_done.subscribe();
        self.session_tasks.start_shutdown(runtime, async move {
            playback.close().await;
            bounded_drain(deadline, async {
                match done.wait_for(|done| *done).await {
                    Ok(_) => true,
                    Err(_) => {
                        log::warn!("accounting writer was cancelled before its drain completed");
                        false
                    }
                }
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
            player: self.player.view_node(),
            catalog: self.catalog.view_node(),
            panel: self.panel.view_node(),
            tracklist: self.tracklist.view_node(),
            search_palette: self.search_palette.view_node(),
            tags: self.tags.view_node(),
            track_tags: self.track_tags.view_node(),
            status: self.status.view_node(),
            library_info: self.library_info.view_node(),
            listening_stats: self.listening_stats.view_node(),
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

    pub(crate) fn publish_last_error(&self, error: crate::AppError) {
        self.status.update(|status| status.last_error = Some(error));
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
            update_self_last_synced(&mut info.devices);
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
            update_self_last_synced(&mut info.devices);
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

    /// Change what the catalog shows; its view follows.
    pub(crate) fn update_catalog_state<T>(&self, f: impl FnOnce(&mut CatalogState) -> T) -> T {
        let mut result = None;
        self.catalog_state.update(|catalog| {
            let had_panel = catalog.panel.is_some();
            result = Some(f(catalog));
            if had_panel && catalog.panel.is_none() {
                self.panel.publish(None);
            }
        });
        self.projections.query_changed();
        result.expect("the catalog update ran")
    }

    /// The library's tracks or tags changed:
    /// the tags and catalog views are computed again.
    pub(crate) fn data_changed(&self) {
        self.projections.data_changed();
    }

    pub(crate) fn files_changed(&self) {
        self.projections.files_changed();
    }

    /// Fill the rail of the published window while its query is still current.
    pub(crate) fn publish_rail_for(
        &self,
        wanted: &CatalogState,
        rail: crate::ListingRail,
        unchanged: impl FnOnce() -> bool,
    ) {
        self.catalog_state.read(|current| {
            if current.version == wanted.version && unchanged() {
                self.catalog.update(|view| {
                    if view.version() == current.version {
                        crate::catalog::apply_rail(view, rail);
                    }
                });
            }
        });
    }

    /// A play intent or a listen was recorded: only the home page shows it.
    pub(crate) fn plays_changed(&self) {
        if self.catalog_state.read(CatalogState::shows_home) {
            self.projections.plays_changed();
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

    /// Publish the catalog, any recomputed panel, and the tag selection for
    /// `computed_for`, unless the catalog state has changed since.
    ///
    /// The check and the publish happen under the catalog state's lock,
    /// so a newer state cannot be installed in between: the view shown is
    /// always one computed for the state shown with it. Returns the state
    /// that was published, including any panel retarget or close.
    /// A panel result of `Some(None)` clears the panel request and view.
    pub(crate) fn publish_catalog_for(
        &self,
        mut computed_for: CatalogState,
        view: Option<CatalogViewModel>,
        panel: Option<Option<PanelViewModel>>,
        preserve_rail: bool,
    ) -> Option<CatalogState> {
        let resolved_panel = match &panel {
            Some(item) => item.as_ref().map(PanelViewModel::page),
            None => computed_for.panel.clone(),
        };
        let publish = |current: &CatalogState| {
            if *current != computed_for {
                log::debug!("discarding catalog view computed for an outdated query");
                return false;
            }
            if let Some(mut view) = view {
                self.catalog.update(|current_view| {
                    merge_preserved_rail(current_view, &mut view, preserve_rail);
                    *current_view = view;
                });
                self.tags.update(|tags| {
                    tags.request = current.library.request();
                    tags.local_only = current.library.local_only;
                });
            }
            if let Some(panel) = panel {
                self.panel.publish(panel);
            }
            true
        };
        let published = if resolved_panel == computed_for.panel {
            self.catalog_state.read(publish)
        } else {
            let mut published = false;
            self.catalog_state.update(|current| {
                published = publish(current);
                if published {
                    current.panel.clone_from(&resolved_panel);
                }
            });
            published
        };
        computed_for.panel = resolved_panel;
        published.then_some(computed_for)
    }

    pub(crate) fn publish_player(&self, player: Option<PlayerViewModel>) {
        self.notifications.player(player.as_ref());
        self.player.publish(player);
    }
}

/// Copy a rail that finished publishing onto `current` into a same-version
/// window whose snapshot was taken while that rail was still loading.
fn merge_preserved_rail(
    current: &CatalogViewModel,
    next: &mut CatalogViewModel,
    preserve_rail: bool,
) {
    if preserve_rail
        && current.version() == next.version()
        && next
            .listing()
            .is_some_and(|listing| listing.rail.ticks.is_empty())
        && let Some(rail) = current
            .listing()
            .filter(|listing| !listing.rail.ticks.is_empty())
            .map(|listing| listing.rail.clone())
    {
        crate::catalog::apply_rail(next, rail);
    }
}

/// Set `this_device`'s `last_synced_at_ms` to the most recent sync across
/// current non-local members (excluding removed devices).
pub(crate) fn update_self_last_synced(devices: &mut [DeviceViewModel]) {
    let latest = devices
        .iter()
        .filter(|device| !device.this_device)
        .filter_map(|device| device.sync.last_synced_at_ms)
        .max();
    for device in devices {
        if device.this_device {
            device.sync.last_synced_at_ms = latest;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{CatalogVersion, ListingRail, SortValue, TracksViewModel};

    fn tracks_view(version: CatalogVersion, rail: ListingRail) -> CatalogViewModel {
        let mut view = TracksViewModel::default();
        view.window.metadata.version = version;
        view.window.metadata.total_count = 100;
        view.window.metadata.rail = rail;
        view.window.metadata.visible_range = 0..20;
        CatalogViewModel::Tracks(view)
    }

    #[test]
    fn same_version_window_preserves_rail_published_mid_scroll() {
        let v1 = CatalogVersion::next();
        let v2 = CatalogVersion::next();
        let populated = ListingRail {
            step: 2,
            ticks: vec![Some(SortValue::Text("A".into()))],
        };
        let current = tracks_view(v1, populated.clone());

        let mut scrolled = tracks_view(v1, ListingRail::default());
        merge_preserved_rail(&current, &mut scrolled, true);
        assert_eq!(scrolled.listing().unwrap().rail, populated);

        // Data change (preserve_rail = false) must not keep a stale rail.
        let mut refreshed = tracks_view(v1, ListingRail::default());
        merge_preserved_rail(&current, &mut refreshed, false);
        assert!(refreshed.listing().unwrap().rail.ticks.is_empty());

        // Different query version must not inherit the old rail.
        let mut next_query = tracks_view(v2, ListingRail::default());
        merge_preserved_rail(&current, &mut next_query, true);
        assert!(next_query.listing().unwrap().rail.ticks.is_empty());
    }
}

use crate::modes::catalog_state::CatalogState;
use crate::runtime::{RuntimeNode, SessionTasks};
use crate::sync::AppNetwork;
use crate::{
    AppCommand, CatalogViewModel, CommandSender, CommandView, DeviceSyncViewModel, DeviceViewModel,
    Library, LibraryInfoViewModel, PlayerViewModel, SearchPaletteViewModel, StatusViewModel,
    TagsViewModel, TrackTagsViewModel, TracklistViewModel, ViewNode,
};
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use tokio::runtime::Handle;

#[derive(Clone)]
pub struct AppView {
    pub player: ViewNode<Option<PlayerViewModel>>,
    pub catalog: ViewNode<CatalogViewModel>,
    pub tracklist: ViewNode<TracklistViewModel>,
    pub search_palette: ViewNode<SearchPaletteViewModel>,
    pub tags: ViewNode<TagsViewModel>,
    pub track_tags: ViewNode<TrackTagsViewModel>,
    pub status: ViewNode<StatusViewModel>,
    pub library_info: ViewNode<LibraryInfoViewModel>,
}

#[derive(Clone)]
pub(crate) struct AppState {
    pub(crate) library: Library,
    pub(crate) audio: Arc<crate::player::AppPlayer>,
    pub(crate) notifications: Arc<crate::notifications::AppNotifications>,
    /// What the catalog should show. Source of truth for the catalog query
    /// and the tag selection; never exposed directly to frontends.
    catalog_state: RuntimeNode<CatalogState>,
    player: RuntimeNode<Option<PlayerViewModel>>,
    catalog: RuntimeNode<CatalogViewModel>,
    tracklist: RuntimeNode<TracklistViewModel>,
    search_palette: RuntimeNode<SearchPaletteViewModel>,
    tags: RuntimeNode<TagsViewModel>,
    track_tags: RuntimeNode<TrackTagsViewModel>,
    status: RuntimeNode<StatusViewModel>,
    library_info: RuntimeNode<LibraryInfoViewModel>,
    session_tasks: Arc<SessionTasks>,
    pub(crate) network: Arc<AppNetwork>,
    /// The imports asked for in this session.
    pub(crate) imports: Arc<crate::imports::ImportQueue>,
    /// Set while a ticker-issued `RefreshPlayback` is queued, so a busy
    /// controller doesn't accumulate a backlog of identical refreshes.
    playback_refresh_pending: Arc<AtomicBool>,
}

/// How often the player position is refreshed while something is playing.
const PLAYBACK_TICK: Duration = Duration::from_millis(500);

impl AppState {
    pub(crate) fn new_with_catalog(
        active_library: Library,
        audio: Arc<crate::player::AppPlayer>,
        initial_catalog: CatalogViewModel,
        initial_tags: TagsViewModel,
        network: Arc<AppNetwork>,
        notifications: Arc<crate::notifications::AppNotifications>,
    ) -> Self {
        let library_info = LibraryInfoViewModel {
            device_name: network.device_name.current(),
            device_id: crate::tape::device_text(active_library.device_id()),
            library_name: active_library.info.name.clone(),
            database_path: active_library.info.db_path.clone(),
            ..LibraryInfoViewModel::default()
        };

        Self {
            library: active_library,
            audio,
            catalog_state: RuntimeNode::named("app.catalog_state", CatalogState::default()),
            player: RuntimeNode::named("app.player", None),
            catalog: RuntimeNode::named("app.catalog", initial_catalog),
            tracklist: RuntimeNode::named("app.tracklist", TracklistViewModel::default()),
            search_palette: RuntimeNode::named(
                "app.search_palette",
                SearchPaletteViewModel::default(),
            ),
            tags: RuntimeNode::named("app.tags", initial_tags),
            track_tags: RuntimeNode::named("app.track_tags", TrackTagsViewModel::default()),
            status: RuntimeNode::named(
                "app.status",
                StatusViewModel {
                    notification_preferences: notifications.preferences(),
                    ..StatusViewModel::default()
                },
            ),
            notifications,
            library_info: RuntimeNode::named("app.library_info", library_info),
            session_tasks: Arc::new(SessionTasks::default()),
            network,
            imports: Arc::default(),
            playback_refresh_pending: Arc::new(AtomicBool::new(false)),
        }
    }

    /// Keep the position in the player view up to date while playing,
    /// independently of any frontend. Nothing else needs it: the player
    /// tells when tracks change (ADR 0007), and the position is read from
    /// it only to be shown.
    ///
    /// The tick goes through the controller queue as `RefreshPlayback`, so it
    /// is serialized with play/pause/seek commands.
    pub(crate) fn start_playback_ticker(
        &self,
        runtime: &Handle,
        commands: CommandSender<AppCommand>,
    ) {
        self.session_tasks.spawn(
            runtime,
            run_playback_ticker(
                self.player.clone(),
                self.playback_refresh_pending.clone(),
                commands,
                PLAYBACK_TICK,
            ),
        );
    }

    /// Called by the `RefreshPlayback` handler once the refresh has run.
    pub(crate) fn playback_refreshed(&self) {
        self.playback_refresh_pending
            .store(false, Ordering::Release);
    }

    /// Stop the long-lived tasks owned by this session. Called when the app
    /// transitions away from this state.
    pub(crate) fn start_shutdown(
        &self,
        runtime: &Handle,
        deadline: std::time::Instant,
    ) -> tokio::sync::watch::Receiver<bool> {
        self.audio.reject_new_commands();
        let audio = self.audio.clone();
        self.session_tasks
            .start_shutdown(runtime, async move { audio.shutdown(deadline).await })
    }

    pub(crate) fn shutdown_finished(&self) -> bool {
        self.session_tasks.is_finished()
    }

    pub(crate) fn to_view(&self) -> AppView {
        AppView {
            player: self.player.view_node(),
            catalog: self.catalog.view_node(),
            tracklist: self.tracklist.view_node(),
            search_palette: self.search_palette.view_node(),
            tags: self.tags.view_node(),
            track_tags: self.track_tags.view_node(),
            status: self.status.view_node(),
            library_info: self.library_info.view_node(),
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

    pub(crate) fn publish_last_error(&self, message: impl Into<String>) {
        let message = message.into();
        self.status
            .update(|status| status.last_error = Some(message));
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
        });
    }

    /// Where syncing stands with each device, by peer id.
    pub(crate) fn publish_sync(&self, sync: HashMap<String, DeviceSyncViewModel>) {
        self.library_info.update(|info| {
            for device in &mut info.devices {
                if let Some(status) = sync.get(&device.peer).cloned() {
                    device.sync = status;
                }
            }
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

    pub(crate) fn publish_downloads(&self, update: impl FnOnce(&mut crate::DownloadsViewModel)) {
        self.library_info.update(|info| update(&mut info.downloads));
    }

    pub(crate) fn publish_invitation(&self, code: Option<String>, message: Option<String>) {
        self.library_info.update(|info| {
            info.invitation_code = code;
            if message.is_some() {
                info.devices_message = message;
            }
        });
    }

    pub(crate) fn catalog_state(&self) -> CatalogState {
        self.catalog_state.current()
    }

    pub(crate) fn update_catalog_state(&self, f: impl FnOnce(&mut CatalogState)) {
        self.catalog_state.update(f);
    }

    /// Publish a catalog view (and the matching tag selection) computed for
    /// `computed_for`, unless the catalog state has changed since.
    ///
    /// The check and the publish happen under the catalog state's read lock,
    /// so a newer state cannot be installed in between. Whoever installs a
    /// newer state reloads and publishes after us, so views computed for
    /// different states can never be published out of order.
    pub(crate) fn publish_catalog_for(&self, computed_for: &CatalogState, view: CatalogViewModel) {
        self.catalog_state.read(|current| {
            if current != computed_for {
                eprintln!("[tape-app] discarding catalog view computed for an outdated query");
                return;
            }
            self.catalog.publish(view);
            let selected_tags = current.selected_tags.clone();
            let local_only = current.local_only;
            self.tags.update(|tags| {
                tags.selected_tags = selected_tags;
                tags.local_only = local_only;
            });
        });
    }

    pub(crate) fn publish_search_palette(&self, results: SearchPaletteViewModel) {
        self.search_palette.publish(results);
    }

    pub(crate) fn update_tags(&self, f: impl FnOnce(&mut TagsViewModel)) {
        self.tags.update(f);
    }

    pub(crate) fn publish_track_tags(&self, tags: TrackTagsViewModel) {
        self.track_tags.publish(tags);
    }

    pub(crate) fn current_track_tags(&self) -> TrackTagsViewModel {
        self.track_tags.current()
    }

    pub(crate) fn current_tags(&self) -> TagsViewModel {
        self.tags.current()
    }

    pub(crate) fn publish_player(&self, player: Option<PlayerViewModel>) {
        self.notifications.player(player.as_ref());
        self.player.publish(player);
    }

    pub(crate) fn publish_tracklist(&self, tracklist: TracklistViewModel) {
        self.tracklist.publish(tracklist);
    }

    pub(crate) fn current_catalog(&self) -> CatalogViewModel {
        self.catalog.current()
    }
}

async fn run_playback_ticker(
    player: RuntimeNode<Option<PlayerViewModel>>,
    pending: Arc<AtomicBool>,
    commands: CommandSender<AppCommand>,
    period: Duration,
) {
    let mut interval = tokio::time::interval(period);
    interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        interval.tick().await;
        let playing = player.read(|player| {
            player
                .as_ref()
                .is_some_and(|player| player.state == crate::PlaybackState::Playing)
        });
        if !playing || pending.swap(true, Ordering::AcqRel) {
            continue;
        }
        if commands.dispatch(AppCommand::RefreshPlayback).is_err() {
            // The session is over.
            break;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::RuntimeCommand;
    use crate::tape::{Session, TapeMode};
    use tokio::sync::{mpsc, watch};

    #[tokio::test]
    async fn ticker_refreshes_only_while_playing_and_never_piles_up() {
        const TICK: Duration = Duration::from_millis(20);
        let player = RuntimeNode::named("test.player", None::<PlayerViewModel>);
        let pending = Arc::new(AtomicBool::new(false));
        let (tx, mut rx) = mpsc::unbounded_channel();
        let (_session_tx, session_rx) = watch::channel(Session {
            generation: 1,
            mode: TapeMode::App,
        });
        let commands = CommandSender::new(tx, session_rx, 1, RuntimeCommand::App);
        let ticker = tokio::spawn(run_playback_ticker(
            player.clone(),
            pending.clone(),
            commands,
            TICK,
        ));

        // Nothing is playing: no refreshes.
        tokio::time::sleep(TICK * 5).await;
        assert!(rx.try_recv().is_err());

        // Playing: one refresh is queued, and no more while it is pending.
        player.publish(Some(PlayerViewModel {
            state: crate::PlaybackState::Playing,
            ..PlayerViewModel::default()
        }));
        tokio::time::sleep(TICK * 5).await;
        let command = rx.try_recv().expect("a refresh should be queued");
        assert!(matches!(
            command.command,
            RuntimeCommand::App(AppCommand::RefreshPlayback)
        ));
        assert!(rx.try_recv().is_err());

        // Once handled, the next tick queues another one.
        pending.store(false, Ordering::Release);
        tokio::time::sleep(TICK * 3).await;
        assert!(rx.try_recv().is_ok());

        ticker.abort();
    }
}

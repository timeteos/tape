use crate::managers::{DownloadManager, SyncManager};
use crate::modes::catalog_state::CatalogState;
use crate::runtime::{RuntimeNode, SessionTasks};
use crate::{
    AppCommand, CatalogViewModel, CommandSender, CommandView, Library, LibraryInfoViewModel,
    PlayerViewModel, ProgressViewModel, ReplicationTaskViewModel, ReplicationViewModel,
    SearchBarViewModel, StatusViewModel, TagsViewModel, TrackAvailability, TracklistViewModel,
    ViewNode,
};
use std::collections::BTreeMap;
use std::sync::Arc;
use tape_core::{PeerConnectionSnapshot, PeerConnectionState, TrackId};
use tape_playback::PlaybackService;
use tape_replication::PeerWatch;
use tokio::runtime::Handle;

#[derive(Clone)]
pub struct AppView {
    pub player: ViewNode<Option<PlayerViewModel>>,
    pub catalog: ViewNode<CatalogViewModel>,
    pub tracklist: ViewNode<TracklistViewModel>,
    pub search: ViewNode<SearchBarViewModel>,
    pub tags: ViewNode<TagsViewModel>,
    pub status: ViewNode<StatusViewModel>,
    pub replication: ViewNode<ReplicationViewModel>,
    pub library_info: ViewNode<LibraryInfoViewModel>,
}

#[derive(Clone)]
pub(crate) struct AppState {
    pub(crate) library: Library,
    #[allow(dead_code)]
    pub(crate) downloads: DownloadManager,
    #[allow(dead_code)]
    pub(crate) sync: SyncManager,
    pub(crate) playback: Arc<dyn PlaybackService>,
    /// What the catalog should show. Source of truth for the catalog query
    /// and the tag selection; never exposed directly to frontends.
    catalog_state: RuntimeNode<CatalogState>,
    player: RuntimeNode<Option<PlayerViewModel>>,
    catalog: RuntimeNode<CatalogViewModel>,
    tracklist: RuntimeNode<TracklistViewModel>,
    search: RuntimeNode<SearchBarViewModel>,
    tags: RuntimeNode<TagsViewModel>,
    status: RuntimeNode<StatusViewModel>,
    replication: RuntimeNode<ReplicationViewModel>,
    library_info: RuntimeNode<LibraryInfoViewModel>,
    session_tasks: Arc<SessionTasks>,
}

impl AppState {
    pub(crate) fn new_with_catalog(
        active_library: Library,
        downloads: DownloadManager,
        sync: SyncManager,
        playback: Arc<dyn PlaybackService>,
        initial_catalog: CatalogViewModel,
        initial_tags: TagsViewModel,
    ) -> Self {
        let library_info = LibraryInfoViewModel {
            library_name: active_library.info.name.clone(),
            database_path: active_library.info.db_path.clone(),
            ..LibraryInfoViewModel::default()
        };

        Self {
            library: active_library,
            downloads,
            sync,
            playback,
            catalog_state: RuntimeNode::named("app.catalog_state", CatalogState::default()),
            player: RuntimeNode::named("app.player", None),
            catalog: RuntimeNode::named("app.catalog", initial_catalog),
            tracklist: RuntimeNode::named("app.tracklist", TracklistViewModel::default()),
            search: RuntimeNode::named("app.search", SearchBarViewModel::default()),
            tags: RuntimeNode::named("app.tags", initial_tags),
            status: RuntimeNode::named("app.status", StatusViewModel::default()),
            replication: RuntimeNode::named("app.replication", ReplicationViewModel::default()),
            library_info: RuntimeNode::named("app.library_info", library_info),
            session_tasks: Arc::new(SessionTasks::default()),
        }
    }

    /// Stop the long-lived tasks owned by this session. Called when the app
    /// transitions away from this state.
    pub(crate) fn shutdown(&self) {
        self.session_tasks.abort_all();
    }

    pub(crate) fn to_view(&self) -> AppView {
        AppView {
            player: self.player.view_node(),
            catalog: self.catalog.view_node(),
            tracklist: self.tracklist.view_node(),
            search: self.search.view_node(),
            tags: self.tags.view_node(),
            status: self.status.view_node(),
            replication: self.replication.view_node(),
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

    pub(crate) fn set_search_query(&self, query: String) {
        self.search.publish(SearchBarViewModel { query });
    }

    pub(crate) fn publish_status(&self, status: StatusViewModel) {
        self.status.publish(status);
    }

    pub(crate) fn publish_last_error(&self, message: impl Into<String>) {
        let message = message.into();
        self.status
            .update(|status| status.last_error = Some(message));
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
            self.tags.update(|tags| tags.selected_tags = selected_tags);
        });
    }

    pub(crate) fn update_tags(&self, f: impl FnOnce(&mut TagsViewModel)) {
        self.tags.update(f);
    }

    pub(crate) fn current_tags(&self) -> TagsViewModel {
        self.tags.current()
    }

    pub(crate) fn publish_player(&self, player: Option<PlayerViewModel>) {
        self.player.publish(player);
    }

    pub(crate) fn publish_tracklist(&self, tracklist: TracklistViewModel) {
        self.tracklist.publish(tracklist);
    }

    pub(crate) fn current_tracklist(&self) -> TracklistViewModel {
        self.tracklist.current()
    }

    pub(crate) fn current_catalog(&self) -> CatalogViewModel {
        self.catalog.current()
    }

    fn update_replication(&self, f: impl FnOnce(&mut ReplicationViewModel)) {
        self.replication_publisher().update(f);
    }

    fn replication_publisher(&self) -> ReplicationPublisher {
        ReplicationPublisher {
            replication: self.replication.clone(),
            library_info: self.library_info.clone(),
        }
    }

    pub(crate) fn publish_pairing_code(&self, pairing_code: Option<String>) {
        self.update_replication(|replication| replication.pairing_code = pairing_code);
    }

    pub(crate) fn publish_download_task(
        &self,
        label: impl Into<String>,
        progress: Option<ProgressViewModel>,
    ) {
        let task = ReplicationTaskViewModel {
            label: label.into(),
            progress,
        };
        self.update_replication(|replication| {
            replication.tasks = vec![task];
            replication.last_error = None;
        });
    }

    pub(crate) fn finish_download_task(&self, error: Option<String>) {
        let replication_error = error.clone();
        self.update_replication(|replication| {
            replication.tasks.clear();
            replication.last_error = replication_error;
        });
        if let Some(error) = error {
            self.publish_last_error(error);
        }
    }

    pub(crate) fn publish_track_availability(&self, updates: BTreeMap<TrackId, TrackAvailability>) {
        self.catalog
            .update(|catalog| update_catalog_availability(catalog, &updates));
        self.tracklist
            .update(|tracklist| update_track_rows(&mut tracklist.rows, &updates));
    }

    pub(crate) fn publish_peer_updates(&self, runtime: &Handle, mut peers: PeerWatch) {
        let publisher = self.replication_publisher();
        self.session_tasks.spawn(runtime, async move {
            publisher.publish_peers(peers.borrow().peers.clone());
            while peers.changed().await.is_ok() {
                publisher.publish_peers(peers.borrow().peers.clone());
            }
        });
    }
}

#[derive(Clone)]
pub(crate) struct ReplicationPublisher {
    replication: RuntimeNode<ReplicationViewModel>,
    library_info: RuntimeNode<LibraryInfoViewModel>,
}

impl ReplicationPublisher {
    /// Atomically mutate the replication view and mirror it into
    /// `library_info.replication`.
    ///
    /// The mirror is written while the replication node's write lock is still
    /// held, so two concurrent writers cannot leave the mirror holding an older
    /// value than the replication node itself. Lock order is always
    /// replication -> library_info.
    fn update(&self, f: impl FnOnce(&mut ReplicationViewModel)) {
        self.replication.update(|replication| {
            f(replication);
            let mirrored = replication.clone();
            self.library_info
                .update(|library_info| library_info.replication = mirrored);
        });
    }

    pub(crate) fn publish_peers(&self, peers: Vec<PeerConnectionSnapshot>) {
        let peers: Vec<crate::PeerViewModel> = peers
            .into_iter()
            .map(|peer| crate::PeerViewModel {
                id: peer.peer_id.0,
                name: peer.device_name,
                status: match peer.state {
                    PeerConnectionState::Available => crate::PeerStatus::Available,
                    PeerConnectionState::Offline | PeerConnectionState::Degraded => {
                        crate::PeerStatus::Offline
                    }
                    PeerConnectionState::Unknown | PeerConnectionState::Connecting => {
                        crate::PeerStatus::Unknown
                    }
                },
            })
            .collect();
        self.update(|replication| replication.peers = peers);
    }
}

fn update_catalog_availability(
    catalog: &mut CatalogViewModel,
    updates: &BTreeMap<TrackId, TrackAvailability>,
) {
    match catalog {
        CatalogViewModel::Tracks(view) => update_track_rows(&mut view.rows, updates),
        CatalogViewModel::Album(view) => update_track_rows(&mut view.tracks, updates),
        CatalogViewModel::Artist(view) => {
            for album in &mut view.albums {
                update_track_rows(&mut album.tracks, updates);
            }
        }
        CatalogViewModel::Albums(_) | CatalogViewModel::Artists(_) => {}
    }
}

fn update_track_rows(
    rows: &mut [crate::TrackRowViewModel],
    updates: &BTreeMap<TrackId, TrackAvailability>,
) {
    for row in rows {
        if let Some(availability) = updates.get(&row.id) {
            row.availability = availability.clone();
        }
    }
}

use crate::managers::{DownloadManager, SyncManager};
use crate::runtime::RuntimeNode;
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
use tokio::runtime::Runtime;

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
    player: RuntimeNode<Option<PlayerViewModel>>,
    catalog: RuntimeNode<CatalogViewModel>,
    tracklist: RuntimeNode<TracklistViewModel>,
    search: RuntimeNode<SearchBarViewModel>,
    tags: RuntimeNode<TagsViewModel>,
    status: RuntimeNode<StatusViewModel>,
    replication: RuntimeNode<ReplicationViewModel>,
    library_info: RuntimeNode<LibraryInfoViewModel>,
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
            player: RuntimeNode::named("app.player", None),
            catalog: RuntimeNode::named("app.catalog", initial_catalog),
            tracklist: RuntimeNode::named("app.tracklist", TracklistViewModel::default()),
            search: RuntimeNode::named("app.search", SearchBarViewModel::default()),
            tags: RuntimeNode::named("app.tags", initial_tags),
            status: RuntimeNode::named("app.status", StatusViewModel::default()),
            replication: RuntimeNode::named("app.replication", ReplicationViewModel::default()),
            library_info: RuntimeNode::named("app.library_info", library_info),
        }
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
        let mut status = self.status.current();
        status.last_error = Some(message.into());
        self.status.publish(status);
    }

    pub(crate) fn publish_catalog(&self, catalog: CatalogViewModel) {
        self.catalog.publish(catalog);
    }

    pub(crate) fn publish_tags(&self, tags: TagsViewModel) {
        self.tags.publish(tags);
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

    pub(crate) fn publish_replication(&self, replication: ReplicationViewModel) {
        self.replication.publish(replication.clone());

        let mut library_info = self.library_info.current();
        library_info.replication = replication;
        self.library_info.publish(library_info);
    }

    pub(crate) fn publish_pairing_code(&self, pairing_code: Option<String>) {
        let mut replication = self.replication.current();
        replication.pairing_code = pairing_code;
        self.publish_replication(replication);
    }

    pub(crate) fn publish_download_task(
        &self,
        label: impl Into<String>,
        progress: Option<ProgressViewModel>,
    ) {
        let mut replication = self.replication.current();
        replication.tasks = vec![ReplicationTaskViewModel {
            label: label.into(),
            progress,
        }];
        replication.last_error = None;
        self.publish_replication(replication);
    }

    pub(crate) fn finish_download_task(&self, error: Option<String>) {
        let mut replication = self.replication.current();
        replication.tasks.clear();
        replication.last_error = error.clone();
        self.publish_replication(replication);
        if let Some(error) = error {
            self.publish_last_error(error);
        }
    }

    pub(crate) fn publish_track_availability(&self, updates: BTreeMap<TrackId, TrackAvailability>) {
        let mut catalog = self.catalog.current();
        update_catalog_availability(&mut catalog, &updates);
        self.catalog.publish(catalog);

        let mut tracklist = self.tracklist.current();
        update_track_rows(&mut tracklist.rows, &updates);
        self.tracklist.publish(tracklist);
    }

    pub(crate) fn publish_peer_updates(&self, runtime: &Runtime, mut peers: PeerWatch) {
        let publisher = ReplicationPublisher {
            replication: self.replication.clone(),
            library_info: self.library_info.clone(),
        };
        runtime.spawn(async move {
            publisher.publish_peers(peers.borrow().peers.clone());
            while peers.changed().await.is_ok() {
                publisher.publish_peers(peers.borrow().peers.clone());
            }
        });
    }

    pub(crate) fn refresh(&self) {
        self.player.refresh();
        self.catalog.refresh();
        self.tracklist.refresh();
        self.search.refresh();
        self.tags.refresh();
        self.status.refresh();
        self.replication.refresh();
        self.library_info.refresh();
    }
}

#[derive(Clone)]
pub(crate) struct ReplicationPublisher {
    replication: RuntimeNode<ReplicationViewModel>,
    library_info: RuntimeNode<LibraryInfoViewModel>,
}

impl ReplicationPublisher {
    pub(crate) fn publish_peers(&self, peers: Vec<PeerConnectionSnapshot>) {
        let mut replication = self.replication.current();
        replication.peers = peers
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
        self.replication.publish(replication.clone());

        let mut library_info = self.library_info.current();
        library_info.replication = replication;
        self.library_info.publish(library_info);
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

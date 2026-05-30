use crate::managers::LibraryAdvertiser;
use crate::managers::{DownloadManager, SyncManager};
use crate::runtime::RuntimeNode;
use crate::{
    AppCommand, CatalogViewModel, CommandSender, CommandView, Library, LibraryInfoViewModel,
    PlayerViewModel, ReplicationViewModel, SearchBarViewModel, StatusViewModel, TagsViewModel,
    TracklistViewModel, ViewNode,
};
use std::sync::Arc;
use std::sync::Mutex;
use tape_playback::PlaybackService;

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
    pub(crate) library_advertiser: Arc<Mutex<Option<LibraryAdvertiser>>>,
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
            library_advertiser: Arc::new(Mutex::new(None)),
            playback,
            player: RuntimeNode::named("app.player", None),
            catalog: RuntimeNode::named("app.catalog", initial_catalog),
            tracklist: RuntimeNode::named("app.tracklist", TracklistViewModel::default()),
            search: RuntimeNode::named("app.search", SearchBarViewModel::default()),
            tags: RuntimeNode::named("app.tags", TagsViewModel::default()),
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

    pub(crate) fn set_library_advertiser(
        &self,
        advertiser: LibraryAdvertiser,
    ) -> Result<(), crate::AppError> {
        *self
            .library_advertiser
            .lock()
            .map_err(|_| crate::AppError::new("library advertiser is unavailable"))? =
            Some(advertiser);
        Ok(())
    }

    pub(crate) fn take_library_advertiser(
        &self,
    ) -> Result<Option<LibraryAdvertiser>, crate::AppError> {
        Ok(self
            .library_advertiser
            .lock()
            .map_err(|_| crate::AppError::new("library advertiser is unavailable"))?
            .take())
    }

    pub(crate) fn publish_catalog(&self, catalog: CatalogViewModel) {
        self.catalog.publish(catalog);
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

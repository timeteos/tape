use crate::runtime::RuntimeNode;
use crate::{
    AppCommand, CatalogViewModel, CommandSender, CommandView, Library, LibraryInfoViewModel,
    PlayerViewModel, ReplicationViewModel, SearchBarViewModel, StatusViewModel, TagsViewModel,
    TracklistViewModel, ViewNode,
};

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
    pub(crate) fn new(active_library: Library) -> Self {
        let library_info = LibraryInfoViewModel {
            library_name: active_library.info.name.clone(),
            database_path: active_library.info.db_path.clone(),
            ..LibraryInfoViewModel::default()
        };

        Self {
            library: active_library,
            player: RuntimeNode::new(None),
            catalog: RuntimeNode::new(CatalogViewModel::default()),
            tracklist: RuntimeNode::new(TracklistViewModel::default()),
            search: RuntimeNode::new(SearchBarViewModel::default()),
            tags: RuntimeNode::new(TagsViewModel::default()),
            status: RuntimeNode::new(StatusViewModel::default()),
            replication: RuntimeNode::new(ReplicationViewModel::default()),
            library_info: RuntimeNode::new(library_info),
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

    pub(crate) fn publish_catalog(&self, catalog: CatalogViewModel) {
        self.catalog.publish(catalog);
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

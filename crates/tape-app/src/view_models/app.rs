use tokio::sync::watch;

use crate::{
    LibraryInfoViewModel, LibraryViewModel, PlayerViewModel, ReplicationViewModel,
    SearchBarViewModel, StatusViewModel, TagsViewModel, TracklistViewModel,
};

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum AppMode {
    Error,
    Setup,
    #[default]
    Home,
}

#[derive(Clone)]
pub struct ViewNode<V> {
    pub view: V,
    pub updates: watch::Receiver<V>,
}

impl<V: Clone> ViewNode<V> {
    pub fn from_receiver(updates: watch::Receiver<V>) -> Self {
        let view = updates.borrow().clone();
        Self { view, updates }
    }
}

#[derive(Clone)]
pub enum AppState {
    Error(ViewNode<StatusViewModel>),
    Setup(SetupState),
    Home(HomeState),
}

#[derive(Clone)]
pub struct SetupState {
    pub device_name: String,
    pub device_id: String,
    pub replication: ViewNode<ReplicationViewModel>,
    pub status: ViewNode<StatusViewModel>,
}

#[derive(Clone)]
pub struct HomeState {
    pub root: ViewNode<AppViewModel>,
    pub player: ViewNode<Option<PlayerViewModel>>,
    pub library: ViewNode<LibraryViewModel>,
    pub tracklist: ViewNode<TracklistViewModel>,
    pub search: ViewNode<SearchBarViewModel>,
    pub tags: ViewNode<TagsViewModel>,
    pub status: ViewNode<StatusViewModel>,
    pub replication: ViewNode<ReplicationViewModel>,
    pub library_info: ViewNode<LibraryInfoViewModel>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct AppViewModel {
    pub player: Option<PlayerViewModel>,
    pub library: LibraryViewModel,
    pub tracklist: TracklistViewModel,
    pub search: SearchBarViewModel,
    pub tags: TagsViewModel,
    pub library_info: LibraryInfoViewModel,
}

use tokio::sync::{mpsc, watch};

use crate::api::AppCommand;
use crate::{
    AppMode, AppViewModel, LibraryInfoViewModel, LibraryViewModel, PlayerViewModel,
    ReplicationViewModel, SearchBarViewModel, StatusViewModel, TagsViewModel, TracklistViewModel,
    ViewNode,
};

pub(crate) struct AppRuntime {
    pub(crate) commands: mpsc::UnboundedSender<AppCommand>,
    pub(crate) mode: RuntimeNode<AppMode>,
    pub(crate) status: RuntimeNode<StatusViewModel>,
    pub(crate) replication: RuntimeNode<ReplicationViewModel>,
    pub(crate) home: HomeRuntimeNodes,
}

#[derive(Clone)]
pub(crate) struct AppPublishers {
    pub(crate) mode: RuntimeNode<AppMode>,
    pub(crate) status: RuntimeNode<StatusViewModel>,
    pub(crate) replication: RuntimeNode<ReplicationViewModel>,
    pub(crate) home: HomeRuntimeNodes,
}

#[derive(Clone)]
pub(crate) struct HomeRuntimeNodes {
    pub(crate) root: RuntimeNode<AppViewModel>,
    pub(crate) player: RuntimeNode<Option<PlayerViewModel>>,
    pub(crate) library: RuntimeNode<LibraryViewModel>,
    pub(crate) tracklist: RuntimeNode<TracklistViewModel>,
    pub(crate) search: RuntimeNode<SearchBarViewModel>,
    pub(crate) tags: RuntimeNode<TagsViewModel>,
    pub(crate) library_info: RuntimeNode<LibraryInfoViewModel>,
}

#[derive(Clone)]
pub(crate) struct RuntimeNode<V> {
    tx: watch::Sender<V>,
}

impl<V: Clone> RuntimeNode<V> {
    pub(crate) fn new(initial: V) -> Self {
        let (tx, _) = watch::channel(initial);
        Self { tx }
    }

    pub(crate) fn current(&self) -> V {
        self.tx.borrow().clone()
    }

    pub(crate) fn view_node(&self) -> ViewNode<V> {
        ViewNode {
            view: self.current(),
            updates: self.tx.subscribe(),
        }
    }

    pub(crate) fn publish(&self, next: V) {
        self.tx.send_replace(next);
    }
}

impl<V: Clone + PartialEq> RuntimeNode<V> {
    pub(crate) fn publish_if_changed(&self, next: V) {
        if *self.tx.borrow() != next {
            self.tx.send_replace(next);
        }
    }
}

impl AppRuntime {
    pub(crate) fn new(
        commands: mpsc::UnboundedSender<AppCommand>,
        mode: AppMode,
        status: StatusViewModel,
        replication: ReplicationViewModel,
        home: HomeRuntimeNodes,
    ) -> Self {
        Self {
            commands,
            mode: RuntimeNode::new(mode),
            status: RuntimeNode::new(status),
            replication: RuntimeNode::new(replication),
            home,
        }
    }

    pub(crate) fn publishers(&self) -> AppPublishers {
        AppPublishers {
            mode: self.mode.clone(),
            status: self.status.clone(),
            replication: self.replication.clone(),
            home: self.home.clone(),
        }
    }
}

impl HomeRuntimeNodes {
    pub(crate) fn new(library_info: LibraryInfoViewModel) -> Self {
        Self {
            root: RuntimeNode::new(AppViewModel::default()),
            player: RuntimeNode::new(None),
            library: RuntimeNode::new(LibraryViewModel::default()),
            tracklist: RuntimeNode::new(TracklistViewModel::default()),
            search: RuntimeNode::new(SearchBarViewModel::default()),
            tags: RuntimeNode::new(TagsViewModel::default()),
            library_info: RuntimeNode::new(library_info),
        }
    }
}

use tokio::sync::{mpsc, watch};

use crate::api::RuntimeCommand;
use crate::{
    AppCommands, AppMode, AppViewModel, AppViewNodes, ErrorCommands, ErrorViewNodes,
    LibraryInfoViewModel, LibraryViewModel, PlayerViewModel, ReplicationViewModel,
    SearchBarViewModel, SetupCommands, SetupViewNodes, StatusViewModel, TagsViewModel,
    TracklistViewModel, ViewNode,
};

pub(crate) struct AppRuntime {
    pub(crate) commands: mpsc::UnboundedSender<RuntimeCommand>,
    pub(crate) mode: RuntimeNode<AppMode>,
    pub(crate) state: RuntimeNode<RuntimeState>,
}

#[derive(Clone)]
pub(crate) enum RuntimeState {
    Error(ErrorRuntimeState),
    Setup(SetupRuntimeState),
    App(AppRuntimeState),
}

#[derive(Clone)]
pub(crate) struct ErrorRuntimeState {
    pub(crate) status: RuntimeNode<StatusViewModel>,
}

#[derive(Clone)]
pub(crate) struct SetupRuntimeState {
    pub(crate) device_name: String,
    pub(crate) device_id: String,
    pub(crate) status: RuntimeNode<StatusViewModel>,
    pub(crate) replication: RuntimeNode<ReplicationViewModel>,
}

#[derive(Clone)]
pub(crate) struct AppRuntimeState {
    pub(crate) status: RuntimeNode<StatusViewModel>,
    pub(crate) replication: RuntimeNode<ReplicationViewModel>,
    pub(crate) nodes: AppRuntimeNodes,
}

#[derive(Clone)]
pub(crate) struct AppPublishers {
    pub(crate) mode: RuntimeNode<AppMode>,
    pub(crate) state: RuntimeNode<RuntimeState>,
}

#[derive(Clone)]
pub(crate) struct AppRuntimeNodes {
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
    pub(crate) fn error(
        commands: mpsc::UnboundedSender<RuntimeCommand>,
        status: StatusViewModel,
    ) -> Self {
        Self::new(
            commands,
            AppMode::Error,
            RuntimeState::Error(ErrorRuntimeState {
                status: RuntimeNode::new(status),
            }),
        )
    }

    pub(crate) fn setup(
        commands: mpsc::UnboundedSender<RuntimeCommand>,
        device_name: String,
        device_id: String,
    ) -> Self {
        Self::new(
            commands,
            AppMode::Setup,
            RuntimeState::Setup(SetupRuntimeState {
                device_name,
                device_id,
                status: RuntimeNode::new(StatusViewModel::default()),
                replication: RuntimeNode::new(ReplicationViewModel::default()),
            }),
        )
    }

    pub(crate) fn app(
        commands: mpsc::UnboundedSender<RuntimeCommand>,
        library_info: LibraryInfoViewModel,
    ) -> Self {
        Self::new(
            commands,
            AppMode::App,
            RuntimeState::App(AppRuntimeState {
                status: RuntimeNode::new(StatusViewModel::default()),
                replication: RuntimeNode::new(ReplicationViewModel::default()),
                nodes: AppRuntimeNodes::new(library_info),
            }),
        )
    }

    fn new(
        commands: mpsc::UnboundedSender<RuntimeCommand>,
        mode: AppMode,
        state: RuntimeState,
    ) -> Self {
        Self {
            commands,
            mode: RuntimeNode::new(mode),
            state: RuntimeNode::new(state),
        }
    }

    pub(crate) fn publishers(&self) -> AppPublishers {
        AppPublishers {
            mode: self.mode.clone(),
            state: self.state.clone(),
        }
    }

    pub(crate) fn error_commands(&self) -> ErrorCommands {
        ErrorCommands::new(
            self.commands.clone(),
            self.mode.view_node().updates,
            AppMode::Error,
            RuntimeCommand::App,
        )
    }

    pub(crate) fn setup_commands(&self) -> SetupCommands {
        SetupCommands::new(
            self.commands.clone(),
            self.mode.view_node().updates,
            AppMode::Setup,
            RuntimeCommand::Setup,
        )
    }

    pub(crate) fn app_commands(&self) -> AppCommands {
        AppCommands::new(
            self.commands.clone(),
            self.mode.view_node().updates,
            AppMode::App,
            RuntimeCommand::App,
        )
    }
}

impl AppPublishers {
    pub(crate) fn enter_app(&self, library_info: LibraryInfoViewModel) {
        if matches!(self.mode.current(), AppMode::App) {
            return;
        }

        let (status, replication) = match self.state.current() {
            RuntimeState::Setup(setup) => (setup.status, setup.replication),
            RuntimeState::App(app) => (app.status, app.replication),
            RuntimeState::Error(error) => (
                error.status,
                RuntimeNode::new(ReplicationViewModel::default()),
            ),
        };

        self.state.publish(RuntimeState::App(AppRuntimeState {
            status,
            replication,
            nodes: AppRuntimeNodes::new(library_info),
        }));
        self.mode.publish_if_changed(AppMode::App);
    }

    pub(crate) fn publish_status(&self, next: StatusViewModel) {
        match self.state.current() {
            RuntimeState::Error(error) => error.status.publish(next),
            RuntimeState::Setup(setup) => setup.status.publish(next),
            RuntimeState::App(app) => app.status.publish(next),
        }
    }

    pub(crate) fn publish_replication(&self, next: ReplicationViewModel) {
        match self.state.current() {
            RuntimeState::Setup(setup) => setup.replication.publish(next),
            RuntimeState::App(app) => app.replication.publish(next),
            RuntimeState::Error(_) => {}
        }
    }

    pub(crate) fn app_nodes(&self) -> Option<AppRuntimeNodes> {
        match self.state.current() {
            RuntimeState::App(app) => Some(app.nodes),
            RuntimeState::Error(_) | RuntimeState::Setup(_) => None,
        }
    }
}

impl RuntimeState {
    pub(crate) fn error_view_nodes(&self) -> Option<ErrorViewNodes> {
        match self {
            Self::Error(error) => Some(ErrorViewNodes {
                status: error.status.view_node(),
            }),
            Self::Setup(_) | Self::App(_) => None,
        }
    }

    pub(crate) fn setup_view_nodes(&self) -> Option<SetupViewNodes> {
        match self {
            Self::Setup(setup) => Some(SetupViewNodes {
                device_name: setup.device_name.clone(),
                device_id: setup.device_id.clone(),
                replication: setup.replication.view_node(),
                status: setup.status.view_node(),
            }),
            Self::Error(_) | Self::App(_) => None,
        }
    }

    pub(crate) fn app_view_nodes(&self) -> Option<AppViewNodes> {
        match self {
            Self::App(app) => Some(AppViewNodes {
                root: app.nodes.root.view_node(),
                player: app.nodes.player.view_node(),
                library: app.nodes.library.view_node(),
                tracklist: app.nodes.tracklist.view_node(),
                search: app.nodes.search.view_node(),
                tags: app.nodes.tags.view_node(),
                status: app.status.view_node(),
                replication: app.replication.view_node(),
                library_info: app.nodes.library_info.view_node(),
            }),
            Self::Error(_) | Self::Setup(_) => None,
        }
    }
}

impl AppRuntimeNodes {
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

use tokio::sync::{mpsc, watch};

use crate::AppError;
use crate::api::{AppCommand, RuntimeCommand, SetupCommand};
use crate::{
    LibraryInfoViewModel, LibraryViewModel, PlayerViewModel, ReplicationViewModel,
    SearchBarViewModel, StatusViewModel, TagsViewModel, TracklistViewModel,
};

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum AppMode {
    Loading,
    Error,
    Setup,
    #[default]
    App,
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

pub struct CommandSender<C> {
    tx: mpsc::UnboundedSender<RuntimeCommand>,
    mode: watch::Receiver<AppMode>,
    expected_mode: AppMode,
    map: fn(C) -> RuntimeCommand,
}

impl<C> Clone for CommandSender<C> {
    fn clone(&self) -> Self {
        Self {
            tx: self.tx.clone(),
            mode: self.mode.clone(),
            expected_mode: self.expected_mode.clone(),
            map: self.map,
        }
    }
}

impl<C> CommandSender<C> {
    pub(crate) fn new(
        tx: mpsc::UnboundedSender<RuntimeCommand>,
        mode: watch::Receiver<AppMode>,
        expected_mode: AppMode,
        map: fn(C) -> RuntimeCommand,
    ) -> Self {
        Self {
            tx,
            mode,
            expected_mode,
            map,
        }
    }

    pub fn dispatch(&self, command: C) -> Result<(), AppError> {
        if *self.mode.borrow() != self.expected_mode {
            return Err(AppError::new(
                "command is no longer valid for the active app mode",
            ));
        }

        self.tx
            .send((self.map)(command))
            .map_err(|_| AppError::new("application controller is no longer running"))
    }
}

pub type AppCommands = CommandSender<AppCommand>;
pub type ErrorCommands = CommandSender<AppCommand>;
pub type SetupCommands = CommandSender<SetupCommand>;

#[derive(Clone)]
pub struct ViewMode<V, C> {
    pub commands: C,
    pub views: V,
}

#[derive(Clone)]
pub enum AppState {
    Loading,
    Error(ViewMode<ErrorViewNodes, ErrorCommands>),
    Setup(SetupState),
    App(AppViewState),
}

pub type SetupState = ViewMode<SetupViewNodes, SetupCommands>;
pub type AppViewState = ViewMode<AppViewNodes, AppCommands>;

#[derive(Clone)]
pub struct ErrorViewNodes {
    pub status: ViewNode<StatusViewModel>,
}

#[derive(Clone)]
pub struct SetupViewNodes {
    pub device_name: String,
    pub device_id: String,
    pub replication: ViewNode<ReplicationViewModel>,
    pub status: ViewNode<StatusViewModel>,
}

#[derive(Clone)]
pub struct AppViewNodes {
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

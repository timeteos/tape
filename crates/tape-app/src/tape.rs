use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use tokio::runtime::{Builder, Runtime};
use tokio::sync::mpsc;

use crate::app::AppState;
use crate::commands::RuntimeCommand;
use crate::managers::ConfigStore;
use crate::runtime::RuntimeNode;
use crate::setup::SetupState;
use crate::{
    AppCommand, AppError, AppView, CommandSender, CommandView, Library, SetupCommand, SetupView,
    ViewNode,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TapeAppConfig {
    pub device_id: String,
    pub device_name: String,
    pub db_path: PathBuf,
    pub library_name: String,
    pub files_path: PathBuf,
}

impl TapeAppConfig {
    pub fn new(device_id: impl Into<String>, db_path: impl Into<PathBuf>) -> Self {
        let db_path = db_path.into();
        Self {
            device_id: device_id.into(),
            device_name: default_device_name(),
            library_name: "Tape Library".to_owned(),
            files_path: default_files_path_for_db(&db_path),
            db_path,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TapeMode {
    Loading,
    Error,
    Setup,
    App,
}

#[derive(Clone)]
pub enum StateView {
    Loading(ViewNode<String>),
    Error(String),
    Setup(CommandView<SetupCommand, SetupView>),
    App(CommandView<AppCommand, AppView>),
}

#[derive(Clone)]
pub struct TapeApp {
    pub(crate) inner: Arc<TapeAppInner>,
}

pub(crate) struct TapeAppInner {
    pub(crate) config: TapeAppConfig,
    #[allow(dead_code)]
    pub(crate) config_store: ConfigStore,
    pub(crate) _runtime: Runtime,
    pub(crate) command_rx: Mutex<mpsc::UnboundedReceiver<RuntimeCommand>>,
    pub(crate) commands: mpsc::UnboundedSender<RuntimeCommand>,
    pub(crate) state: RuntimeNode<TapeState>,
}

#[derive(Clone)]
pub(crate) enum TapeState {
    Loading(RuntimeNode<String>),
    Error(String),
    Setup(SetupState),
    App(AppState),
}

impl TapeApp {
    pub fn open(config: TapeAppConfig) -> Result<Self, AppError> {
        let runtime = Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|error| AppError::new(format!("failed to build tokio runtime: {error}")))?;
        let config_store = runtime
            .block_on(ConfigStore::open(config.db_path.clone()))
            .map_err(|error| AppError::new(format!("failed to open config store: {error}")))?;

        let initial_state = TapeState::Setup(SetupState::new(
            config.device_name.clone(),
            config.device_id.clone(),
        ));

        Ok(Self::with_state(
            config,
            config_store,
            runtime,
            initial_state,
        ))
    }

    pub fn view_state(&self) -> StateView {
        match self.inner.state.current() {
            TapeState::Loading(message) => StateView::Loading(message.view_node()),
            TapeState::Error(message) => StateView::Error(message),
            TapeState::Setup(setup) => StateView::Setup(
                setup.to_command_view(self.command_sender(TapeMode::Setup, RuntimeCommand::Setup)),
            ),
            TapeState::App(app) => StateView::App(
                app.to_command_view(self.command_sender(TapeMode::App, RuntimeCommand::App)),
            ),
        }
    }

    pub fn mode(&self) -> TapeMode {
        self.inner.state.current().mode()
    }

    pub fn config(&self) -> &TapeAppConfig {
        &self.inner.config
    }

    pub fn db_path(&self) -> &Path {
        &self.inner.config.db_path
    }

    pub fn show_loading(&self, message: impl Into<String>) {
        self.set_state(TapeState::Loading(RuntimeNode::new(message.into())));
    }

    pub fn show_error(&self, message: impl Into<String>) {
        self.set_state(TapeState::Error(message.into()));
    }

    pub fn enter_app(&self, library: Library) {
        self.set_state(TapeState::App(AppState::new(library)));
    }

    pub fn enter_setup(&self) {
        self.set_state(TapeState::Setup(SetupState::new(
            self.inner.config.device_name.clone(),
            self.inner.config.device_id.clone(),
        )));
    }

    fn set_state(&self, state: TapeState) {
        self.inner.state.publish(state);
    }

    fn with_state(
        config: TapeAppConfig,
        config_store: ConfigStore,
        runtime: Runtime,
        state: TapeState,
    ) -> Self {
        let (commands, command_rx) = mpsc::unbounded_channel();

        Self {
            inner: Arc::new(TapeAppInner {
                config,
                config_store,
                _runtime: runtime,
                command_rx: Mutex::new(command_rx),
                commands,
                state: RuntimeNode::new(state),
            }),
        }
    }

    fn command_sender<C>(
        &self,
        expected_mode: TapeMode,
        map: fn(C) -> RuntimeCommand,
    ) -> CommandSender<C> {
        CommandSender::new(
            self.inner.commands.clone(),
            self.inner.state.view_node().updates,
            expected_mode,
            map,
        )
    }
}

impl TapeState {
    pub(crate) fn mode(&self) -> TapeMode {
        match self {
            Self::Loading(_) => TapeMode::Loading,
            Self::Error(_) => TapeMode::Error,
            Self::Setup(_) => TapeMode::Setup,
            Self::App(_) => TapeMode::App,
        }
    }
}

fn default_device_name() -> String {
    std::env::var("HOSTNAME")
        .or_else(|_| std::env::var("COMPUTERNAME"))
        .ok()
        .filter(|name| !name.trim().is_empty())
        .unwrap_or_else(|| format!("tape-{}", &uuid::Uuid::new_v4().to_string()[..8]))
}

fn default_files_path_for_db(db_path: &Path) -> PathBuf {
    db_path
        .parent()
        .map(|parent| parent.join("files"))
        .unwrap_or_else(|| PathBuf::from("files"))
}

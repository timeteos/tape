pub struct TapeApp {
    pub(crate) inner: Arc<TapeAppInner>,
}

pub struct TapeAppInner {
    pub config: TapeAppConfig,
    pub _runtime: Runtime,
    pub state_update: watch::Receiver<V>,
    pub state: TapeState,
}

#[derive(Clone)]
pub enum TapeState {
    Loading(RuntimeNode<String>),
    Error(String),
    Setup(SetupState),
    App(AppState),
}

#[derive(Clone)]
pub enum StateView {
    Loading(ViewNode<String>),
    Error(String),
    Setup(CommandView<SetupCommand, SetupView>),
    App(CommandView<AppCommand, AppView>),
}

impl TapeApp {
    pub fn view_state(&self) -> StateView {
        match self.inner.state {
            TapeState::Loading(loading_info) => StateView::Loading(loading_info.view_node()),
            TapeState::Error(err) => StateView::Error(err),
            TapeState::Setup(setup_state) => StateView::Setup(setup_state.to_command_view()),
            TapeState::App(app_state) => StateView::Setup(app_state.to_command_view()),
        }
    }
}
pub(crate) mod app;
mod setup;

use std::sync::Weak;

use tokio::sync::mpsc;

use crate::AppError;
use crate::commands::RuntimeCommand;
use crate::tape::{TapeApp, TapeAppInner, TapeState};

pub(crate) struct TapeController<'a> {
    app: &'a TapeApp,
}

impl<'a> TapeController<'a> {
    pub(crate) fn new(app: &'a TapeApp) -> Self {
        Self { app }
    }

    pub(crate) async fn handle(&self, command: RuntimeCommand) -> Result<(), AppError> {
        match (self.app.inner.state.current(), command) {
            (TapeState::Setup(state), RuntimeCommand::Setup(command)) => {
                setup::handle(self.app, state, command).await
            }
            (TapeState::App(state), RuntimeCommand::App(command)) => {
                app::handle(self.app, state, command).await
            }
            _ => Err(AppError::new("command does not match the active app state")),
        }
    }
}

/// The single controller task: owns the command queue and handles commands
/// one at a time, in the order they were dispatched, on the app's runtime.
///
/// Frontends never execute controller code themselves; `CommandSender::dispatch`
/// only enqueues. Results reach the UI through the view-model watch channels,
/// and controller errors are published into the active mode's
/// `StatusViewModel::last_error` instead of being returned to the caller.
///
/// The task holds only a weak reference to the app, so dropping the last
/// `TapeApp` shuts the runtime (and this task) down.
pub(crate) async fn run_controller(
    app: Weak<TapeAppInner>,
    mut commands: mpsc::UnboundedReceiver<RuntimeCommand>,
) {
    eprintln!("[tape-app] controller started");
    while let Some(command) = commands.recv().await {
        let Some(inner) = app.upgrade() else {
            break;
        };
        let app = TapeApp { inner };
        if let Err(error) = TapeController::new(&app).handle(command).await {
            eprintln!("[tape-app] command failed: {}", error.message);
            app.inner.state.current().report_error(error.message);
        }
    }
    eprintln!("[tape-app] controller stopped");
}

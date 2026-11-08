pub(crate) mod app;
mod setup;

#[cfg(test)]
pub(crate) use setup::join_library::join_at;

use std::sync::Weak;

use tokio::sync::mpsc;

use crate::AppError;
use crate::commands::{RuntimeCommand, SessionCommand};
use crate::tape::{TapeApp, TapeAppInner, TapeState};

pub(crate) struct TapeController<'a> {
    app: &'a TapeApp,
}

impl<'a> TapeController<'a> {
    pub(crate) fn new(app: &'a TapeApp) -> Self {
        Self { app }
    }

    /// Handle one command. Errors are reported into the status of the state the
    /// command ran against (not whatever state is current once it finishes).
    pub(crate) async fn handle(&self, command: SessionCommand) {
        let (session, state) = self.app.current_session_state();
        if session.generation != command.generation {
            // Queued for a session that has since been replaced (e.g. a click
            // on the old library right before switching libraries). Applying
            // it to the new state would act on the wrong data, so drop it.
            eprintln!(
                "[tape-app] dropping command for stale session generation={} current={}",
                command.generation, session.generation
            );
            return;
        }

        let result = match (state.clone(), command.command) {
            (TapeState::Setup(state), RuntimeCommand::Setup(command)) => {
                setup::handle(self.app, state, command).await
            }
            (TapeState::App(state), RuntimeCommand::App(command)) => {
                app::handle(self.app, state, command).await
            }
            _ => Err(AppError::new("command does not match the active app state")),
        };
        if let Err(error) = result {
            eprintln!("[tape-app] command failed: {}", error.message);
            state.report_error(error.message);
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
    mut commands: mpsc::UnboundedReceiver<SessionCommand>,
) {
    eprintln!("[tape-app] controller started");
    while let Some(command) = commands.recv().await {
        let Some(inner) = app.upgrade() else {
            break;
        };
        let app = TapeApp { inner };
        TapeController::new(&app).handle(command).await;
    }
    eprintln!("[tape-app] controller stopped");
}

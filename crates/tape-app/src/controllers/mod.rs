pub(crate) mod app;
mod setup;

use tokio::sync::mpsc;

use crate::AppError;
use crate::commands::RuntimeCommand;
use crate::tape::{TapeApp, TapeState};

pub(crate) struct TapeController<'a> {
    app: &'a TapeApp,
}

impl<'a> TapeController<'a> {
    pub(crate) fn new(app: &'a TapeApp) -> Self {
        Self { app }
    }

    pub(crate) fn handle(&self, command: RuntimeCommand) -> Result<(), AppError> {
        match (self.app.inner.state.current(), command) {
            (TapeState::Setup(state), RuntimeCommand::Setup(command)) => {
                setup::handle(self.app, state, command)
            }
            (TapeState::App(state), RuntimeCommand::App(command)) => {
                app::handle(self.app, state, command)
            }
            _ => Err(AppError::new("command does not match the active app state")),
        }
    }
}

impl TapeApp {
    pub fn handle_next_command(&self) -> Result<bool, AppError> {
        let command = {
            let mut commands = self
                .inner
                .command_rx
                .lock()
                .map_err(|_| AppError::new("application command queue is unavailable"))?;

            match commands.try_recv() {
                Ok(command) => command,
                Err(mpsc::error::TryRecvError::Empty) => return Ok(false),
                Err(mpsc::error::TryRecvError::Disconnected) => {
                    return Err(AppError::new("application command queue is closed"));
                }
            }
        };

        TapeController::new(self).handle(command)?;
        Ok(true)
    }
}

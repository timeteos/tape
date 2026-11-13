use crate::catalog::tags;
use crate::commands::AppCommand;
use crate::devices::{self, leave};
use crate::state::app::AppState;
use crate::{AppError, TapeApp};

/// Route a command to its owner. Playback and file commands only join their
/// owner's queue: a worker of the session runs them, so a slow one does not
/// hold the controller. The others are quick, or only queue, and run here.
pub(crate) async fn handle(
    app: &TapeApp,
    state: AppState,
    command: AppCommand,
) -> Result<(), AppError> {
    match command {
        AppCommand::Playback(command) => {
            let request = state
                .catalog_state
                .read(|catalog| crate::playback::PlaybackRequest::capture(catalog, command));
            state.queue_playback(request);
            Ok(())
        }
        AppCommand::Files(command) => {
            state.queue_files(command);
            Ok(())
        }
        AppCommand::Catalog(command) => {
            crate::catalog::handle(&state, command);
            Ok(())
        }
        AppCommand::Imports(command) => crate::files::imports::handle(&state, command),
        AppCommand::Tags(command) => tags::handle(&state, command).await,
        AppCommand::Devices(command) => devices::handle(&state, command).await,
        AppCommand::Notifications(command) => crate::notifications::handle(&state, command).await,
        AppCommand::LeaveLibrary => leave::handle(app, &state).await,
    }
}

mod create_library;
pub(crate) mod join_library;

use crate::commands::SetupCommand;
use crate::modes::setup::SetupState;
use crate::{AppError, TapeApp};

pub(crate) async fn handle(
    app: &TapeApp,
    state: SetupState,
    command: SetupCommand,
) -> Result<(), AppError> {
    match command {
        SetupCommand::CreateLibrary { name } => create_library::handle(app, &state, name).await,
        SetupCommand::JoinLibrary { code } => join_library::handle(app, &state, &code).await,
    }
}

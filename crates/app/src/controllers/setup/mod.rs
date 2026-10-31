mod create_library;
mod discovery;
mod pairing;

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
        SetupCommand::StartLibraryDiscovery => discovery::start(&state).await,
        SetupCommand::StopLibraryDiscovery => discovery::stop(&state).await,
        SetupCommand::SubmitPairingCode { peer_id, code } => {
            pairing::submit_code(app, &state, peer_id, code).await
        }
    }
}

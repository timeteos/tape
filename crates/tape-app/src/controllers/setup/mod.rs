mod create_library;
mod discovery;
mod pairing;

use crate::commands::SetupCommand;
use crate::modes::setup::SetupState;
use crate::{AppError, TapeApp};

pub(crate) fn handle(
    app: &TapeApp,
    state: SetupState,
    command: SetupCommand,
) -> Result<(), AppError> {
    match command {
        SetupCommand::CreateLibrary { name } => create_library::handle(app, &state, name),
        SetupCommand::StartLibraryDiscovery => discovery::start(app, &state),
        SetupCommand::StopLibraryDiscovery => discovery::stop(&state),
        SetupCommand::SubmitPairingCode { peer_id, code } => {
            pairing::submit_code(app, &state, peer_id, code)
        }
    }
}

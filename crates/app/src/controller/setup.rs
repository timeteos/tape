use crate::commands::SetupCommand;
use crate::devices::{create_library, join_library};
use crate::state::setup::SetupState;
use crate::{AppError, TapeApp};

pub(crate) async fn handle(
    app: &TapeApp,
    state: SetupState,
    command: SetupCommand,
) -> Result<(), AppError> {
    match command {
        SetupCommand::UpdateDeviceSettings(change) => state
            .device
            .update_settings(|settings| settings.apply(change))
            .await
            .map(|_| ()),
        SetupCommand::CreateLibrary { name } => create_library::handle(app, &state, name).await,
        SetupCommand::JoinLibrary { code } => join_library::handle(app, &state, &code).await,
    }
}

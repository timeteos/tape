use crate::commands::OnboardingCommand;
use crate::devices::{create_library, join_library};
use crate::state::onboarding::OnboardingState;
use crate::{AppError, StatusViewModel, TapeApp};

pub(crate) async fn handle(
    app: &TapeApp,
    state: OnboardingState,
    command: OnboardingCommand,
) -> Result<(), AppError> {
    match command {
        OnboardingCommand::UpdateDeviceSettings(change) => state
            .device
            .update_settings(|settings| settings.apply(change))
            .await
            .map(|_| ()),
        OnboardingCommand::CreateLibrary { .. } | OnboardingCommand::JoinLibrary { .. }
            if state.is_joining() =>
        {
            Err(AppError::Invalid(
                "a library is already being joined".to_owned(),
            ))
        }
        OnboardingCommand::CreateLibrary { name } => {
            state.publish_status(StatusViewModel::default());
            create_library::handle(app, &state, name).await
        }
        OnboardingCommand::JoinLibrary { code } => join_library::handle(app, &state, &code).await,
        OnboardingCommand::Finish => {
            state.finish();
            Ok(())
        }
    }
}

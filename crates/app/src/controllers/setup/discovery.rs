use crate::AppError;
use crate::modes::setup::SetupState;

pub(crate) async fn start(state: &SetupState) -> Result<(), AppError> {
    eprintln!("[tape-app] setup command start library discovery");
    state.start_library_discovery_subscription()
}

pub(crate) async fn stop(state: &SetupState) -> Result<(), AppError> {
    eprintln!("[tape-app] setup command stop library discovery");
    state.stop_library_discovery_subscription()
}

use crate::modes::setup::SetupState;
use crate::{AppError, TapeApp};

pub(crate) fn start(app: &TapeApp, state: &SetupState) -> Result<(), AppError> {
    eprintln!("[tape-app] setup command start library discovery");
    state.start_library_discovery_subscription(&app.inner._runtime)
}

pub(crate) fn stop(state: &SetupState) -> Result<(), AppError> {
    eprintln!("[tape-app] setup command stop library discovery");
    state.stop_library_discovery_subscription()
}

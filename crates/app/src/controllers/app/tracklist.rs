use tape_core::tracklist::TrackListPosition;

use crate::AppError;
use crate::modes::app::AppState;

pub(crate) async fn activate(
    state: &AppState,
    _position: TrackListPosition,
) -> Result<(), AppError> {
    not_implemented(state, "activate tracklist entry")
}

pub(crate) async fn clear(state: &AppState) -> Result<(), AppError> {
    not_implemented(state, "clear tracklist")
}

pub(crate) async fn restart_current(state: &AppState) -> Result<(), AppError> {
    not_implemented(state, "restart current track")
}

fn not_implemented(state: &AppState, action: &str) -> Result<(), AppError> {
    state.publish_last_error(format!("{action} is not implemented yet"));
    Ok(())
}

use tape_core::tracklist::TrackListPosition;

use crate::modes::app::AppState;
use crate::{AppError, StatusViewModel};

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
    state.publish_status(StatusViewModel {
        last_error: Some(format!("{action} is not implemented yet")),
        ..StatusViewModel::default()
    });
    Ok(())
}

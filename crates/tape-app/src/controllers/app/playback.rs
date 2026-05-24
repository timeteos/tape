use tape_core::TrackId;

use crate::app::AppState;
use crate::{AppError, StatusViewModel};

pub(crate) fn play_track(state: &AppState, _track_id: TrackId) -> Result<(), AppError> {
    not_implemented(state, "play track")
}

pub(crate) fn toggle(state: &AppState) -> Result<(), AppError> {
    not_implemented(state, "toggle playback")
}

pub(crate) fn seek(state: &AppState, _position_ms: u64) -> Result<(), AppError> {
    not_implemented(state, "seek")
}

pub(crate) fn previous(state: &AppState) -> Result<(), AppError> {
    not_implemented(state, "previous track")
}

pub(crate) fn skip(state: &AppState) -> Result<(), AppError> {
    not_implemented(state, "skip")
}

fn not_implemented(state: &AppState, action: &str) -> Result<(), AppError> {
    state.publish_status(StatusViewModel {
        last_error: Some(format!("{action} is not implemented yet")),
        ..StatusViewModel::default()
    });
    Ok(())
}

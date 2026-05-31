use tape_core::{TagId, TrackId};

use crate::modes::app::AppState;
use crate::{AppError, StatusViewModel};

pub(crate) fn toggle_track_tag(
    state: &AppState,
    _track_id: TrackId,
    _tag_id: TagId,
) -> Result<(), AppError> {
    not_implemented(state, "toggle track tag")
}

pub(crate) fn create(
    state: &AppState,
    _name: String,
    _track_id: Option<TrackId>,
) -> Result<(), AppError> {
    not_implemented(state, "create tag")
}

fn not_implemented(state: &AppState, action: &str) -> Result<(), AppError> {
    state.publish_status(StatusViewModel {
        last_error: Some(format!("{action} is not implemented yet")),
        ..StatusViewModel::default()
    });
    Ok(())
}

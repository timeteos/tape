use tape_core::TrackId;

use crate::app::AppState;
use crate::{AppError, ReplicationViewModel, StatusViewModel};

pub(crate) fn start_pairing_server(state: &AppState) -> Result<(), AppError> {
    state.publish_replication(ReplicationViewModel {
        pairing_code: Some("000000".to_owned()),
        ..ReplicationViewModel::default()
    });
    Ok(())
}

pub(crate) fn cancel_pairing_server(state: &AppState) -> Result<(), AppError> {
    state.publish_replication(ReplicationViewModel::default());
    Ok(())
}

pub(crate) fn sync_library(state: &AppState) -> Result<(), AppError> {
    not_implemented(state, "sync library")
}

pub(crate) fn download_track(state: &AppState, _track_id: TrackId) -> Result<(), AppError> {
    not_implemented(state, "download track")
}

pub(crate) fn download_tracks(state: &AppState, _track_ids: Vec<TrackId>) -> Result<(), AppError> {
    not_implemented(state, "download tracks")
}

pub(crate) fn refresh_peer_statuses(state: &AppState) -> Result<(), AppError> {
    not_implemented(state, "refresh peer statuses")
}

fn not_implemented(state: &AppState, action: &str) -> Result<(), AppError> {
    state.publish_status(StatusViewModel {
        last_error: Some(format!("{action} is not implemented yet")),
        ..StatusViewModel::default()
    });
    Ok(())
}

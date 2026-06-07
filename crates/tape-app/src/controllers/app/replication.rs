use tape_core::TrackId;

use crate::modes::app::AppState;
use crate::tape::TapeApp;
use crate::{AppError, StatusViewModel};

pub(crate) fn start_pairing_server(app: &TapeApp, state: &AppState) -> Result<(), AppError> {
    eprintln!("[tape-app] app command start pairing advertisement");
    let state = state.clone();
    let connection = app.inner.services.connection.clone();
    app.inner._runtime.spawn(async move {
        match connection.start_pairing().await {
            Ok(session) => {
                eprintln!(
                    "[tape-app] app pairing advertisement started code_len={} expires_at_unix_ms={}",
                    session.code.as_str().len(),
                    session.expires_at_unix_ms
                );
                state.publish_pairing_code(Some(session.code.0));
            }
            Err(error) => state.publish_last_error(error.message),
        }
    });
    Ok(())
}

pub(crate) fn cancel_pairing_server(app: &TapeApp, state: &AppState) -> Result<(), AppError> {
    eprintln!("[tape-app] app command stop pairing advertisement");
    let state = state.clone();
    let connection = app.inner.services.connection.clone();
    app.inner._runtime.spawn(async move {
        if let Err(error) = connection.stop_pairing().await {
            state.publish_last_error(error.message);
        }
        state.publish_pairing_code(None);
    });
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

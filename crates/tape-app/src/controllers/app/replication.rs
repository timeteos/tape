use tape_core::TrackId;

use crate::modes::app::AppState;
use crate::tape::TapeApp;
use crate::{AppError, ReplicationViewModel, StatusViewModel};

pub(crate) fn start_pairing_server(app: &TapeApp, state: &AppState) -> Result<(), AppError> {
    eprintln!("[tape-app] app command start pairing advertisement");
    let state = state.clone();
    let library = state.library.clone();
    let device_id = app.config().device_id.clone();
    let device_name = app.config().device_name.clone();
    app.inner._runtime.spawn(async move {
        let mut advertiser = match library.advertiser(device_id, device_name) {
            Ok(advertiser) => advertiser,
            Err(error) => {
                state.publish_last_error(error.message);
                return;
            }
        };

        match advertiser.start_pairing_advertisement().await {
            Ok(advertisement) => {
                eprintln!(
                    "[tape-app] app pairing advertisement started code_len={} expires_at_unix_ms={}",
                    advertisement.pairing_code.len(),
                    advertisement.expires_at_unix_ms
                );
                if let Err(error) = state.set_library_advertiser(advertiser) {
                    state.publish_last_error(error.message);
                    return;
                }
                state.publish_replication(ReplicationViewModel {
                    pairing_code: Some(advertisement.pairing_code),
                    ..ReplicationViewModel::default()
                });
            }
            Err(error) => state.publish_last_error(error.message),
        }
    });
    Ok(())
}

pub(crate) fn cancel_pairing_server(app: &TapeApp, state: &AppState) -> Result<(), AppError> {
    eprintln!("[tape-app] app command stop pairing advertisement");
    let state = state.clone();
    let advertiser = state.take_library_advertiser()?;
    app.inner._runtime.spawn(async move {
        if let Some(mut advertiser) = advertiser {
            if let Err(error) = advertiser.stop_pairing_advertisement().await {
                state.publish_last_error(error.message);
            }
        }
        state.publish_replication(ReplicationViewModel::default());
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

use std::collections::BTreeMap;

use tape_core::TrackId;

use crate::managers::{DownloadEvent, DownloadJobState};
use crate::modes::app::AppState;
use crate::tape::TapeApp;
use crate::{AppError, TrackAvailability};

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

pub(crate) fn download_track(
    app: &TapeApp,
    state: &AppState,
    track_id: TrackId,
) -> Result<(), AppError> {
    download_tracks(app, state, vec![track_id])
}

pub(crate) fn download_tracks(
    app: &TapeApp,
    state: &AppState,
    track_ids: Vec<TrackId>,
) -> Result<(), AppError> {
    let downloads = state.downloads.clone();
    let library = state.library.clone();
    let state = state.clone();
    app.inner._runtime.spawn(async move {
        let event_state = state.clone();
        let event_track_ids = track_ids.clone();
        let result = downloads
            .download_tracks_with_events(&library, track_ids.clone(), move |event| {
                publish_download_event(&event_state, &event_track_ids, event);
            })
            .await;

        let availability = track_availability(&library, &track_ids).await;
        match availability {
            Ok(availability) => state.publish_track_availability(availability),
            Err(error) => state.publish_last_error(error.message),
        }
        if let Err(error) = result {
            state.finish_download_task(Some(error.message));
        }
    });
    Ok(())
}

pub(crate) fn refresh_peer_statuses(state: &AppState) -> Result<(), AppError> {
    not_implemented(state, "refresh peer statuses")
}

fn not_implemented(state: &AppState, action: &str) -> Result<(), AppError> {
    state.publish_last_error(format!("{action} is not implemented yet"));
    Ok(())
}

fn publish_download_event(state: &AppState, track_ids: &[TrackId], event: DownloadEvent) {
    match event {
        DownloadEvent::Progress { progress, .. } => {
            state.publish_download_task(
                download_label("Downloading", track_ids.len()),
                Some(progress),
            );
        }
        DownloadEvent::JobChanged(snapshot) => match snapshot.state {
            DownloadJobState::Pending => {
                state.publish_track_availability(
                    track_ids
                        .iter()
                        .cloned()
                        .map(|track_id| (track_id, TrackAvailability::Downloading))
                        .collect(),
                );
                state.publish_download_task(download_label("Queued", track_ids.len()), None);
            }
            DownloadJobState::Running => state.publish_download_task(
                download_label("Downloading", track_ids.len()),
                snapshot.progress,
            ),
            DownloadJobState::WaitingForConnection => state.publish_download_task(
                download_label("Waiting for connection to download", track_ids.len()),
                snapshot.progress,
            ),
            DownloadJobState::Completed => state.finish_download_task(None),
            DownloadJobState::Failed(message) => state.finish_download_task(Some(message)),
            DownloadJobState::Cancelled => {
                state.finish_download_task(Some("Download was cancelled".to_owned()))
            }
        },
    }
}

async fn track_availability(
    library: &crate::Library,
    track_ids: &[TrackId],
) -> Result<BTreeMap<TrackId, TrackAvailability>, AppError> {
    let mut availability = BTreeMap::new();
    for track_id in track_ids {
        let track = library
            .catalog
            .track(track_id)
            .await
            .map_err(|error| AppError::new(format!("catalog error: {error:?}")))?
            .ok_or_else(|| AppError::new(format!("track {} does not exist", track_id.0)))?;
        let value = match library
            .catalog
            .blob_entry(&track.blob_id)
            .await
            .map_err(|error| AppError::new(format!("catalog error: {error:?}")))?
        {
            Some(entry) if entry.status == tape_catalog::BlobCacheStatus::Downloading => {
                TrackAvailability::Downloading
            }
            Some(entry) if entry.status == tape_catalog::BlobCacheStatus::Present => entry
                .local_path
                .filter(|path| path.exists())
                .map(TrackAvailability::Local)
                .unwrap_or(TrackAvailability::Remote),
            _ => TrackAvailability::Remote,
        };
        availability.insert(track_id.clone(), value);
    }
    Ok(availability)
}

fn download_label(action: &str, count: usize) -> String {
    if count == 1 {
        format!("{action} track")
    } else {
        format!("{action} {count} tracks")
    }
}

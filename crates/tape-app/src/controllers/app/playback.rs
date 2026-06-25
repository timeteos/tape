use tape_core::TrackId;
use tape_core::TrackSource;
use tape_playback::{PlaybackError, PlaybackSnapshot, PlaybackStatus};

use crate::modes::app::AppState;
use crate::tape::TapeApp;
use crate::{
    AppError, CatalogViewModel, PlayerViewModel, TrackAvailability, TrackRowViewModel,
    TracklistViewModel,
};

const PLAYER_ARTWORK_EDGE_PX: u32 = 256;

pub(crate) fn play_track(
    app: &TapeApp,
    state: &AppState,
    track_id: TrackId,
) -> Result<(), AppError> {
    eprintln!("[tape-app] playback play track id={}", track_id.0);
    let result = match queue_from_current_catalog(state, &track_id) {
        Some((queue, start_at)) => app.inner._runtime.block_on(async {
            state.playback.replace_queue(queue, Some(start_at)).await?;
            state.playback.play().await
        }),
        None => app
            .inner
            ._runtime
            .block_on(state.playback.play_track(track_id)),
    };
    publish_result(app, state, result)
}

pub(crate) fn toggle(app: &TapeApp, state: &AppState) -> Result<(), AppError> {
    let snapshot = app.inner._runtime.block_on(state.playback.snapshot());
    let result = match snapshot {
        Ok(snapshot) if snapshot.status == PlaybackStatus::Playing => {
            eprintln!("[tape-app] playback pause");
            app.inner._runtime.block_on(state.playback.pause())
        }
        Ok(_) => {
            eprintln!("[tape-app] playback play");
            app.inner._runtime.block_on(state.playback.play())
        }
        Err(error) => Err(error),
    };
    publish_result(app, state, result)
}

pub(crate) fn seek(app: &TapeApp, state: &AppState, position_ms: u64) -> Result<(), AppError> {
    eprintln!("[tape-app] playback seek position_ms={position_ms}");
    let result = app
        .inner
        ._runtime
        .block_on(state.playback.seek(position_ms));
    publish_result(app, state, result)
}

pub(crate) fn previous(app: &TapeApp, state: &AppState) -> Result<(), AppError> {
    eprintln!("[tape-app] playback previous");
    let result = app.inner._runtime.block_on(state.playback.previous());
    publish_result(app, state, result)
}

pub(crate) fn skip(app: &TapeApp, state: &AppState) -> Result<(), AppError> {
    eprintln!("[tape-app] playback skip");
    let result = app.inner._runtime.block_on(state.playback.skip());
    publish_result(app, state, result)
}

pub(crate) fn refresh(app: &TapeApp, state: &AppState) -> Result<(), AppError> {
    let result = app.inner._runtime.block_on(state.playback.snapshot());
    publish_result(app, state, result)
}

fn publish_result(
    app: &TapeApp,
    state: &AppState,
    result: Result<PlaybackSnapshot, PlaybackError>,
) -> Result<(), AppError> {
    match result {
        Ok(snapshot) => {
            let view = app
                .inner
                ._runtime
                .block_on(player_view_model(state, &snapshot))?;
            state.publish_player(view);
            publish_tracklist_if_queue_changed(app, state, &snapshot)?;
        }
        Err(error) => {
            eprintln!("[tape-app] playback error: {error}");
            state.publish_last_error(error.to_string());
        }
    }

    Ok(())
}

fn publish_tracklist_if_queue_changed(
    app: &TapeApp,
    state: &AppState,
    snapshot: &PlaybackSnapshot,
) -> Result<(), AppError> {
    let current = state.current_tracklist();
    let current_queue_matches = current.total_count == snapshot.queue.len()
        && current.rows.len() == snapshot.queue.len()
        && current
            .rows
            .iter()
            .map(|row| &row.id)
            .eq(snapshot.queue.iter());

    if current_queue_matches {
        return Ok(());
    }

    let tracklist = app
        .inner
        ._runtime
        .block_on(tracklist_view_model(state, snapshot))?;
    state.publish_tracklist(tracklist);
    Ok(())
}

fn queue_from_current_catalog(
    state: &AppState,
    track_id: &TrackId,
) -> Option<(Vec<TrackId>, usize)> {
    let queue = match state.current_catalog() {
        CatalogViewModel::Tracks(view) => view.rows.into_iter().map(|row| row.id).collect(),
        CatalogViewModel::Album(view) => view.tracks.into_iter().map(|row| row.id).collect(),
        CatalogViewModel::Artist(view) => view
            .albums
            .into_iter()
            .flat_map(|album| album.tracks.into_iter().map(|row| row.id))
            .collect(),
        CatalogViewModel::Albums(_) | CatalogViewModel::Artists(_) => Vec::new(),
    };

    let start_at = queue.iter().position(|candidate| candidate == track_id)?;
    Some((queue, start_at))
}

async fn player_view_model(
    state: &AppState,
    snapshot: &PlaybackSnapshot,
) -> Result<Option<PlayerViewModel>, AppError> {
    let Some(resolved_track) = snapshot.current_track.clone() else {
        return Ok(None);
    };

    let track = state
        .library
        .catalog
        .track(&resolved_track.track_id)
        .await
        .map_err(|error| AppError::new(format!("catalog error: {error:?}")))?;

    let artwork_path = match track.as_ref().and_then(|track| track.cover_art.as_ref()) {
        Some(blob_id) => {
            let original_path = state
                .library
                .catalog
                .blob_entry(blob_id)
                .await
                .map_err(|error| AppError::new(format!("catalog error: {error:?}")))?
                .and_then(|entry| entry.local_path);
            state.library.artwork_path_for_view(
                Some(blob_id),
                original_path,
                PLAYER_ARTWORK_EDGE_PX,
            )
        }
        None => None,
    };

    let title = track
        .as_ref()
        .map(|track| track.title.clone())
        .unwrap_or_else(|| resolved_track.title.clone());
    let artist = track
        .as_ref()
        .map(|track| track.artist_name.clone())
        .unwrap_or_else(|| resolved_track.artist_name.clone());
    let album = track.as_ref().and_then(|track| track.album_title.clone());
    let duration_ms = track
        .as_ref()
        .and_then(|track| track.duration_seconds)
        .map(u64::from)
        .map(|seconds| seconds * 1_000)
        .or(resolved_track.duration_ms);

    Ok(Some(PlayerViewModel {
        track_id: Some(resolved_track.track_id),
        title,
        artist,
        album,
        state: playback_state(snapshot.status),
        position_ms: snapshot.position_ms,
        duration_ms,
        artwork_path,
    }))
}

fn playback_state(status: PlaybackStatus) -> crate::PlaybackState {
    match status {
        PlaybackStatus::Stopped => crate::PlaybackState::Stopped,
        PlaybackStatus::Playing => crate::PlaybackState::Playing,
        PlaybackStatus::Paused => crate::PlaybackState::Paused,
    }
}

async fn tracklist_view_model(
    state: &AppState,
    snapshot: &PlaybackSnapshot,
) -> Result<TracklistViewModel, AppError> {
    let rows = track_rows_for_queue(state, &snapshot.queue).await?;
    Ok(TracklistViewModel {
        total_count: snapshot.queue.len(),
        visible_range: 0..rows.len(),
        rows,
    })
}

async fn track_rows_for_queue(
    state: &AppState,
    queue: &[TrackId],
) -> Result<Vec<TrackRowViewModel>, AppError> {
    let mut rows = Vec::with_capacity(queue.len());

    for track_id in queue {
        let Some(track) = state
            .library
            .catalog
            .track(track_id)
            .await
            .map_err(|error| AppError::new(format!("catalog error: {error:?}")))?
        else {
            continue;
        };

        let artwork_path = match track.cover_art.as_ref() {
            Some(blob_id) => {
                let original_path = state
                    .library
                    .catalog
                    .blob_entry(blob_id)
                    .await
                    .map_err(|error| AppError::new(format!("catalog error: {error:?}")))?
                    .and_then(|entry| entry.local_path);
                state
                    .library
                    .artwork_path_for_view(Some(blob_id), original_path, 64)
            }
            None => None,
        };
        let availability = track_availability(state, &track).await?;

        rows.push(TrackRowViewModel {
            id: track.id,
            title: track.title,
            artist: track.artist_name,
            album: track.album_title,
            tag_ids: track.tags,
            artwork_path,
            duration_ms: track
                .duration_seconds
                .map(u64::from)
                .map(|seconds| seconds * 1_000),
            availability,
        });
    }

    Ok(rows)
}

async fn track_availability(
    state: &AppState,
    track: &tape_core::Track,
) -> Result<TrackAvailability, AppError> {
    let entry = state
        .library
        .catalog
        .blob_entry(&track.blob_id)
        .await
        .map_err(|error| AppError::new(format!("catalog error: {error:?}")))?;
    match entry {
        Some(entry) if entry.status == tape_catalog::BlobCacheStatus::Downloading => {
            Ok(TrackAvailability::Downloading)
        }
        Some(entry) if entry.status == tape_catalog::BlobCacheStatus::Present => Ok(entry
            .local_path
            .filter(|path| path.exists())
            .map(TrackAvailability::Local)
            .unwrap_or(TrackAvailability::Remote)),
        _ => match &track.source {
            TrackSource::LocalFile { path } if path.exists() => {
                Ok(TrackAvailability::Local(path.clone()))
            }
            TrackSource::Missing => Ok(TrackAvailability::Missing),
            _ => Ok(TrackAvailability::Remote),
        },
    }
}

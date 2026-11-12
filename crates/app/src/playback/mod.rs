//! The app's playback commands, as commands to `tape_player::Playback`
//! (ADR 0007), and the views made from its state.
//!
//! The hard rule: a track whose file is not on this device is never played
//! nor queued. Lists are filtered to the tracks that are here before they
//! reach `Playback`, and a single track is checked.

pub(crate) mod listens;
pub(crate) mod player;
pub(crate) mod source;

use std::collections::HashMap;

use tape_catalog::Track;
use tape_core::{TrackFilter, TrackId, TrackQuery, ops};
use tape_player::{Command, Playback, PlaybackState};

use crate::catalog::TRACK_ARTWORK_EDGE_PX;
use crate::playback::source::LibraryTracks;
use crate::state::app::AppState;
use crate::{
    AppError, CatalogViewModel, FileStatus, PlayerViewModel, TrackRowViewModel, TracklistViewModel,
    duration_ms,
};

const PLAYER_ARTWORK_EDGE_PX: u32 = 256;
/// How many entries of the tape the tracklist view holds.
const TRACKLIST_ROWS: usize = 500;

pub(crate) async fn play_track(state: &AppState, track_id: TrackId) -> Result<(), AppError> {
    play_from_view(state, track_id, None).await
}

pub(crate) async fn play_track_shuffled(
    state: &AppState,
    track_id: TrackId,
) -> Result<(), AppError> {
    play_from_view(state, track_id, Some(rand::random())).await
}

/// Plays the view the track is in (the tracks of it that are here), from
/// that track; a track outside the view plays alone.
async fn play_from_view(
    state: &AppState,
    track_id: TrackId,
    shuffle: Option<u64>,
) -> Result<(), AppError> {
    let guard = state.audio.command_guard().await?;
    let track = op_id(&track_id)?;
    let tracks = tracks_here_in_view(state);
    let command = match tracks.iter().position(|candidate| *candidate == track) {
        Some(start) => Command::PlayList {
            tracks,
            start,
            shuffle,
        },
        None => {
            ensure_here(state, track).await?;
            Command::PlayTrack(track)
        }
    };
    send(state, &guard, command).await
}

pub(crate) async fn play_next(state: &AppState, track_id: TrackId) -> Result<(), AppError> {
    let guard = state.audio.command_guard().await?;
    let track = op_id(&track_id)?;
    ensure_here(state, track).await?;
    send(state, &guard, Command::PlayNext(vec![track])).await
}

pub(crate) async fn add_to_queue(state: &AppState, track_id: TrackId) -> Result<(), AppError> {
    let guard = state.audio.command_guard().await?;
    let track = op_id(&track_id)?;
    ensure_here(state, track).await?;
    send(state, &guard, Command::AddToQueue(vec![track])).await
}

/// Shows the position again (the ticker asks for it while playing).
pub(crate) async fn refresh(state: &AppState) -> Result<(), AppError> {
    state.playback_refreshed();
    publish(state).await
}

/// A command for what is playing: nothing happens if nothing is.
pub(crate) async fn transport(state: &AppState, command: Command) -> Result<(), AppError> {
    let guard = state.audio.command_guard().await?;
    if let Some(playback) = guard.live().await {
        playback.command(command).await;
        publish(state).await?;
    }
    Ok(())
}

/// A command that starts or queues tracks: makes the player if there is no
/// live one (the first play, or after the player died).
async fn send(
    state: &AppState,
    guard: &crate::playback::player::PlayerCommand<'_>,
    command: Command,
) -> Result<(), AppError> {
    let playback = guard.get_or_create(state).await?;
    playback.command(command).await;
    publish(state).await
}

fn op_id(track_id: &TrackId) -> Result<ops::TrackId, AppError> {
    ops::TrackId::try_from(track_id).map_err(|_| AppError::Invalid("invalid track id".to_owned()))
}

async fn ensure_here(state: &AppState, track: ops::TrackId) -> Result<(), AppError> {
    let tracks = LibraryTracks {
        library: state.library.clone(),
    };
    match tracks.item(track).await {
        Some(_) => Ok(()),
        None => Err(AppError::NotOnDevice),
    }
}

/// The tracks of the catalog view that are on this device.
fn tracks_here_in_view(state: &AppState) -> Vec<ops::TrackId> {
    state.catalog.read(|view| {
        let rows: Vec<&TrackRowViewModel> = match view {
            CatalogViewModel::Tracks(view) => view.rows.iter().collect(),
            CatalogViewModel::Album(view) => view.tracks.iter().collect(),
            CatalogViewModel::Artist(view) => view
                .albums
                .iter()
                .flat_map(|album| album.tracks.iter())
                .collect(),
            CatalogViewModel::Albums(_) | CatalogViewModel::Artists(_) => Vec::new(),
        };
        rows.into_iter()
            .filter(|row| matches!(row.file, FileStatus::Local(_)))
            .filter_map(|row| op_id(&row.id).ok())
            .collect()
    })
}

/// Publishes the player and, if it changed, the tracklist, from what
/// `Playback` says now. The position is read from the player here, when it
/// is shown.
pub(crate) async fn publish(state: &AppState) -> Result<(), AppError> {
    let mut version = state.audio.publishing.lock().await;
    let Some(playback) = state.audio.current() else {
        return Ok(());
    };
    let snapshot = playback.state().borrow().clone();
    let position_ms = playback.position_ms().await;
    let player = player_view_model(state, &snapshot, position_ms).await?;
    state.publish_player(player);
    if *version != snapshot.version {
        let tracklist = tracklist_view_model(state, &playback).await?;
        state.tracklist.publish(tracklist);
        *version = snapshot.version;
    }
    Ok(())
}

async fn player_view_model(
    state: &AppState,
    snapshot: &PlaybackState,
    position_ms: u64,
) -> Result<Option<PlayerViewModel>, AppError> {
    let Some(current) = snapshot.current else {
        return Ok(None);
    };
    let track_id = TrackId::from(current);
    let Some(track) = state.library.catalog.track(&track_id).await? else {
        return Ok(None);
    };

    let artwork_path = match track.cover_art.as_ref() {
        Some(blob_id) => {
            let original_path = state
                .library
                .local_files([blob_id])
                .await?
                .path(Some(blob_id));
            state.library.artwork_path_for_view(
                Some(blob_id),
                original_path,
                PLAYER_ARTWORK_EDGE_PX,
            )
        }
        None => None,
    };

    Ok(Some(PlayerViewModel {
        track_id: Some(track_id),
        title: track.title,
        artist: track.artist,
        album: track.album,
        state: playback_state(snapshot.status),
        position_ms,
        duration_ms: duration_ms(track.duration_seconds),
        artwork_path,
    }))
}

fn playback_state(status: tape_player::PlayerState) -> crate::PlaybackState {
    match status {
        tape_player::PlayerState::Stopped => crate::PlaybackState::Stopped,
        tape_player::PlayerState::Playing => crate::PlaybackState::Playing,
        tape_player::PlayerState::Paused => crate::PlaybackState::Paused,
    }
}

async fn tracklist_view_model(
    state: &AppState,
    playback: &Playback,
) -> Result<TracklistViewModel, AppError> {
    let (total_count, head, ids, added_count, added_ids) = playback
        .tracklist(|tracklist| {
            let end = tracklist.len().min(TRACKLIST_ROWS);
            let ids: Vec<TrackId> = tracklist
                .entries(0..end)
                .into_iter()
                .map(|entry| TrackId::from(entry.track))
                .collect();
            let added = tracklist.added();
            let added_ids: Vec<TrackId> = added
                .iter()
                .take(TRACKLIST_ROWS)
                .map(|entry| TrackId::from(entry.track))
                .collect();
            (
                tracklist.len(),
                tracklist.head(),
                ids,
                added.len(),
                added_ids,
            )
        })
        .await;
    let rows = track_rows_for_queue(state, &ids).await?;
    let added = track_rows_for_queue(state, &added_ids).await?;
    Ok(TracklistViewModel {
        total_count,
        visible_range: 0..rows.len(),
        rows,
        head,
        added,
        added_count,
    })
}

async fn track_rows_for_queue(
    state: &AppState,
    queue: &[TrackId],
) -> Result<Vec<TrackRowViewModel>, AppError> {
    if queue.is_empty() {
        return Ok(Vec::new());
    }
    let tracks = state
        .library
        .catalog
        .tracks(TrackQuery::new().filter(TrackFilter::Ids(queue.to_vec())))
        .await?;
    let by_id: HashMap<&TrackId, &Track> = tracks.iter().map(|track| (&track.id, track)).collect();
    // Back in queue order; a track queued twice shows twice.
    let tracks: Vec<&Track> = queue
        .iter()
        .filter_map(|id| by_id.get(id).copied())
        .collect();
    // What the device has of their files, in one look.
    let local = state
        .library
        .local_files(
            tracks
                .iter()
                .flat_map(|track| [Some(&track.blob_id), track.cover_art.as_ref()])
                .flatten(),
        )
        .await?;
    Ok(tracks
        .into_iter()
        .map(|track| {
            let artwork_path = track.cover_art.as_ref().and_then(|blob_id| {
                state.library.artwork_path_for_view(
                    Some(blob_id),
                    local.path(Some(blob_id)),
                    TRACK_ARTWORK_EDGE_PX,
                )
            });
            // The tape holds tracks that were here: no failure to show.
            let file = local.file_status(Some(&track.blob_id), &HashMap::new());
            TrackRowViewModel {
                id: track.id.clone(),
                title: track.title.clone(),
                artist: track.artist.clone(),
                album: track.album.clone(),
                artwork_path,
                duration_ms: duration_ms(track.duration_seconds),
                blob: Some(track.blob_id.clone()),
                file,
                // The tape holds tracks that are here: nothing to report.
                reported_on: Vec::new(),
            }
        })
        .collect())
}

/// Jumping to the head starts the current track over.
pub(crate) async fn restart_current(state: &AppState) -> Result<(), AppError> {
    let guard = state.audio.command_guard().await?;
    let Some(playback) = guard.live().await else {
        return Ok(());
    };
    if let Some(head) = playback.tracklist(|tracklist| tracklist.head()).await {
        playback.command(Command::Jump(head)).await;
        publish(state).await?;
    }
    Ok(())
}

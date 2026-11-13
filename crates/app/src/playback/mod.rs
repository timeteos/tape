//! The app's playback commands, as commands to `tape_player::Playback`
//! (ADR 0007), and the views made from its state.
//!
//! The hard rule: a track whose file is not on this device is never played
//! nor queued. Lists are filtered to the tracks that are here before they
//! reach `Playback`, and a single track is checked.
//!
//! Command handlers only translate and send; one session task watches the
//! state and publishes the player and tracklist views, another shows
//! problems, and listen accounting reads the events (`accounting.rs`).

pub(crate) mod accounting;
pub(crate) mod listens;
pub(crate) mod source;

use std::collections::HashMap;

use tape_catalog::Track;
use tape_core::{TrackFilter, TrackId, TrackQuery, ops};
use tape_player::{Command, PlaybackEvent, PlaybackState};
use tokio::sync::{broadcast, watch};

use crate::catalog::TRACK_ARTWORK_EDGE_PX;
use crate::playback::source::LibraryTracks;
use crate::state::app::AppState;
use crate::{
    AppError, PlaybackCommand, PlayerViewModel, TrackRowViewModel, TracklistViewModel, duration_ms,
};

const PLAYER_ARTWORK_EDGE_PX: u32 = 256;
/// How many entries of the tape the tracklist view holds.
const TRACKLIST_ROWS: usize = 500;

/// Run one playback command to its end: the playback owner's worker calls
/// this for each command, in the order queued.
pub(crate) async fn handle(state: &AppState, command: PlaybackCommand) -> Result<(), AppError> {
    let command = match command {
        PlaybackCommand::PlayTrack(track_id) => return play_track(state, track_id).await,
        PlaybackCommand::PlayTrackShuffled(track_id) => {
            return play_track_shuffled(state, track_id).await;
        }
        PlaybackCommand::PlayNext(track_id) => return play_next(state, track_id).await,
        PlaybackCommand::AddToQueue(track_id) => return add_to_queue(state, track_id).await,
        PlaybackCommand::RestartCurrentTrack => {
            restart_current(state).await;
            return Ok(());
        }
        PlaybackCommand::TogglePlayback => Command::Toggle,
        PlaybackCommand::Seek(position) => Command::Seek(position),
        PlaybackCommand::Previous => Command::Previous,
        PlaybackCommand::Skip => Command::Next,
        PlaybackCommand::ActivateTracklistEntry(position) => Command::Jump(position),
        PlaybackCommand::SwapTracklistEntries(a, b) => Command::Swap(a, b),
        PlaybackCommand::ClearTracklist => Command::Clear,
        PlaybackCommand::ActivateQueuedEntry(index) => Command::JumpAdded(index),
        PlaybackCommand::SwapQueuedEntries(a, b) => Command::SwapAdded(a, b),
        PlaybackCommand::RemoveQueuedEntry(index) => Command::RemoveAdded(index),
        PlaybackCommand::ClearQueue => Command::ClearAdded,
    };
    transport(state, command).await;
    Ok(())
}

pub(crate) async fn play_track(state: &AppState, track_id: TrackId) -> Result<(), AppError> {
    play_from_view(state, track_id, None).await
}

pub(crate) async fn play_track_shuffled(
    state: &AppState,
    track_id: TrackId,
) -> Result<(), AppError> {
    play_from_view(state, track_id, Some(rand::random())).await
}

/// Plays the listing shown (the tracks of it that are here), from that
/// track; a track outside the listing plays alone. The listing is read from
/// the catalog, not the view model, which may hold only a window of it.
async fn play_from_view(
    state: &AppState,
    track_id: TrackId,
    shuffle: Option<u64>,
) -> Result<(), AppError> {
    let track = op_id(&track_id)?;
    let query = state
        .catalog_state
        .read(crate::catalog::listing_tracks_query);
    if let Some(base) = query {
        let query = TrackQuery {
            filter: crate::catalog::with_local(base.filter),
            ..base
        };
        let ids = state.library.catalog.track_ids(query).await?;
        let tracks: Vec<ops::TrackId> = ids.iter().filter_map(|id| op_id(id).ok()).collect();
        if let Some(start) = tracks.iter().position(|candidate| *candidate == track) {
            // The catalog may still list a file deleted behind its back.
            ensure_here(state, track).await?;
            state
                .playback
                .command(Command::PlayList {
                    tracks,
                    start,
                    shuffle,
                })
                .await;
            return Ok(());
        }
    }
    ensure_here(state, track).await?;
    state.playback.command(Command::PlayTrack(track)).await;
    Ok(())
}

pub(crate) async fn play_next(state: &AppState, track_id: TrackId) -> Result<(), AppError> {
    let track = op_id(&track_id)?;
    ensure_here(state, track).await?;
    state.playback.command(Command::PlayNext(vec![track])).await;
    Ok(())
}

pub(crate) async fn add_to_queue(state: &AppState, track_id: TrackId) -> Result<(), AppError> {
    let track = op_id(&track_id)?;
    ensure_here(state, track).await?;
    state
        .playback
        .command(Command::AddToQueue(vec![track]))
        .await;
    Ok(())
}

/// A command for what is playing. It publishes nothing; the publisher task
/// follows the state.
pub(crate) async fn transport(state: &AppState, command: Command) {
    state.playback.command(command).await;
}

/// Jumping to the head starts the current track over.
pub(crate) async fn restart_current(state: &AppState) {
    if let Some(head) = state.playback.tracklist(|tracklist| tracklist.head()).await {
        state.playback.command(Command::Jump(head)).await;
    }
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

/// The track the player view shows, read once: a move of the position or a
/// change of status republishes without touching the database.
struct CachedTrack {
    id: ops::TrackId,
    track_id: TrackId,
    title: String,
    artist: String,
    album: Option<String>,
    duration_ms: Option<u64>,
    artwork_path: Option<std::path::PathBuf>,
}

/// Watches the state and publishes the player and tracklist views. The only
/// publisher of those two nodes. The tracklist is rebuilt only when the
/// version changes; the track is re-read only when it changes.
pub(crate) async fn publish_loop(state: AppState, mut states: watch::Receiver<PlaybackState>) {
    let mut cached: Option<CachedTrack> = None;
    let mut version = u64::MAX;
    loop {
        let snapshot = states.borrow_and_update().clone();
        match player_view_model(&state, &snapshot, &mut cached).await {
            Ok(player) => state.publish_player(player),
            Err(error) => {
                state.publish_last_error(error);
                cached = None;
            }
        }
        if version != snapshot.version {
            match tracklist_view_model(&state).await {
                Ok(tracklist) => {
                    state.tracklist.publish(tracklist);
                    version = snapshot.version;
                }
                Err(error) => state.publish_last_error(error),
            }
        }
        if states.changed().await.is_err() {
            return;
        }
    }
}

async fn player_view_model(
    state: &AppState,
    snapshot: &PlaybackState,
    cached: &mut Option<CachedTrack>,
) -> Result<Option<PlayerViewModel>, AppError> {
    let Some(current) = snapshot.current else {
        *cached = None;
        return Ok(None);
    };
    let known = match cached {
        Some(known) if known.id == current => known,
        slot => {
            let Some(fresh) = current_track(state, current).await? else {
                *slot = None;
                return Ok(None);
            };
            slot.insert(fresh)
        }
    };
    Ok(Some(PlayerViewModel {
        track_id: Some(known.track_id.clone()),
        title: known.title.clone(),
        artist: known.artist.clone(),
        album: known.album.clone(),
        state: playback_state(snapshot.status),
        position: snapshot.position,
        duration_ms: known.duration_ms,
        artwork_path: known.artwork_path.clone(),
    }))
}

async fn current_track(
    state: &AppState,
    current: ops::TrackId,
) -> Result<Option<CachedTrack>, AppError> {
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
    Ok(Some(CachedTrack {
        id: current,
        track_id,
        title: track.title,
        artist: track.artist,
        album: track.album,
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

async fn tracklist_view_model(state: &AppState) -> Result<TracklistViewModel, AppError> {
    let (total_count, head, ids, added_count, added_ids) = state
        .playback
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
                blob: Some(track.blob_id),
                file,
                // The tape holds tracks that are here: nothing to report.
                reported_on: Vec::new(),
            }
        })
        .collect())
}

/// Shows playback problems: a track whose file is not here, one the
/// player could not play, a player that could not be made. Its own task, so
/// the title read waits for nothing else. Ends with the event stream.
pub(crate) async fn problems_loop(state: AppState, mut events: broadcast::Receiver<PlaybackEvent>) {
    loop {
        match events.recv().await {
            Ok(PlaybackEvent::Missing(track)) => {
                let title = title(&state, track).await;
                state
                    .publish_last_error(AppError::Failed(format!("{title} is not on this device")));
            }
            Ok(PlaybackEvent::Failed { track, reason }) => {
                let title = title(&state, track).await;
                state
                    .publish_last_error(AppError::Failed(format!("cannot play {title}: {reason}")));
            }
            Ok(PlaybackEvent::Error(reason)) => {
                state.publish_last_error(AppError::Failed(reason));
            }
            Ok(_) => {}
            Err(broadcast::error::RecvError::Lagged(_)) => {}
            Err(broadcast::error::RecvError::Closed) => return,
        }
    }
}

async fn title(state: &AppState, track: ops::TrackId) -> String {
    match state.library.catalog.track(&track.into()).await {
        Ok(Some(track)) => track.title,
        _ => "a track".to_owned(),
    }
}

//! Listening to the two tracks of a duel side by side, before choosing.
//!
//! The preview has a player of its own, made by the platform's factory on
//! the first preview (`create_preview`: on a phone, without the system's
//! controls): it is not `Playback` (ADR 0007), so it never touches
//! the tracklist, the listens or the system's media controls. It plays one
//! track at a time; each track of the duel keeps where it was left, so
//! going back to it resumes it. The main player pauses when a preview
//! starts, and a preview pauses when the main player starts.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Instant;

use tape_core::{TrackId, ops};
use tape_player::{Command, Player, PlayerEvent, PlayerFactory, PlayerState, Position, Window};
use tokio::sync::{Mutex, mpsc};

use crate::playback::source::LibraryTracks;
use crate::state::app::AppState;
use crate::{AppError, AppResult};

pub(crate) struct DuelPreview {
    players: Arc<dyn PlayerFactory>,
    inner: Mutex<Inner>,
}

#[derive(Default)]
struct Inner {
    /// Made on the first preview, for the rest of the session.
    player: Option<Box<dyn Player>>,
    /// The track in the player's window, and that window's generation.
    loaded: Option<(TrackId, u64)>,
    /// Where the loaded track is while it plays. Counted here: the player
    /// tells its position only once it has caught up with a seek.
    playing: Option<Position>,
    /// Where each track of the duel was left (not the one playing).
    positions: HashMap<TrackId, u64>,
    generation: u64,
    /// The session ended: nothing plays any more.
    closed: bool,
}

impl DuelPreview {
    pub(crate) fn new(players: Arc<dyn PlayerFactory>) -> Self {
        Self {
            players,
            inner: Mutex::default(),
        }
    }
}

/// Plays `track`, a track of the duel shown whose file is here: from `at`
/// (ms) if given, else from where it was left, or pauses it if it plays.
/// Another track playing pauses where it is.
///
/// The lock is never held while waiting (for the file, the main player):
/// the session may close meanwhile, so it is checked again after.
pub(crate) async fn play(state: &AppState, track: TrackId, at: Option<u64>) -> AppResult<()> {
    if !shown(state, &track) {
        return Ok(());
    }
    let preview = &state.duel_preview;
    let needs_player = {
        let mut inner = preview.inner.lock().await;
        if inner.closed {
            return Ok(());
        }
        if at.is_none() && inner.plays(&track) {
            inner.pause();
            publish(state, &inner);
            return Ok(());
        }
        inner.player.is_none()
    };
    let id = ops::TrackId::try_from(&track)
        .map_err(|error| AppError::Failed(format!("track id: {error}")))?;
    let tracks = LibraryTracks {
        library: state.library.clone(),
        settings: state.device.settings.clone(),
    };
    let mut item = tracks.item(id).await.ok_or(AppError::NotOnDevice)?;
    let made = if needs_player {
        Some(preview.players.create_preview().map_err(AppError::Failed)?)
    } else {
        None
    };
    // Watched from before the pause, so the main player starting again
    // after it is seen.
    let main = state.playback.state();
    let main_playing = main.borrow().status == PlayerState::Playing;
    if main_playing {
        state.playback.command(Command::Pause).await;
    }

    let mut inner = preview.inner.lock().await;
    if inner.closed || !shown(state, &track) {
        return Ok(());
    }
    if let Some((player, events)) = made
        && inner.player.is_none()
    {
        inner.player = Some(player);
        state.spawn_session_task(
            &tokio::runtime::Handle::current(),
            follow(state.clone(), events, main),
        );
    }
    if inner.player.is_none() {
        return Ok(());
    }
    inner.pause();
    let same = inner
        .loaded
        .as_ref()
        .is_some_and(|(loaded, _)| *loaded == track);
    let from = at.unwrap_or_else(|| inner.positions.get(&track).copied().unwrap_or(0));
    if !same {
        inner.generation += 1;
        let generation = inner.generation;
        item.id = generation;
        inner
            .player
            .as_mut()
            .expect("checked above")
            .set_window(Window {
                items: vec![item],
                current: 0,
                if_playing: None,
                generation,
                seq: generation,
            });
        inner.loaded = Some((track, generation));
    }
    let player = inner.player.as_mut().expect("checked above");
    if !same || at.is_some() {
        player.seek(from);
    }
    player.play();
    inner.playing = Some(Position {
        ms: from,
        at: Instant::now(),
        moving: true,
    });
    publish(state, &inner);
    Ok(())
}

/// Whether `track` is in the duel shown, its file here.
fn shown(state: &AppState, track: &TrackId) -> bool {
    state.ranking.read(|view| {
        view.duel.as_ref().is_some_and(|duel| {
            [&duel.left, &duel.right]
                .iter()
                .any(|shown| shown.id == *track && shown.local)
        })
    })
}

/// Stops the preview and forgets where the tracks were: the duel shown
/// changes, or the user left it.
pub(crate) async fn stop(state: &AppState) {
    let mut inner = state.duel_preview.inner.lock().await;
    if let Some(player) = inner.player.as_mut() {
        player.stop();
    }
    inner.loaded = None;
    inner.playing = None;
    inner.positions.clear();
    publish(state, &inner);
}

impl Inner {
    fn plays(&self, track: &TrackId) -> bool {
        self.playing.is_some()
            && self
                .loaded
                .as_ref()
                .is_some_and(|(loaded, _)| loaded == track)
    }

    /// Pauses the track playing, remembering where.
    fn pause(&mut self) {
        let Some(playing) = self.playing.take() else {
            return;
        };
        if let Some(player) = self.player.as_mut() {
            player.pause();
        }
        if let Some((track, _)) = &self.loaded {
            self.positions.insert(track.clone(), playing.now());
        }
    }

    fn position(&self, track: &TrackId) -> Position {
        let loaded = self
            .loaded
            .as_ref()
            .is_some_and(|(loaded, _)| loaded == track);
        match self.playing {
            Some(playing) if loaded => playing,
            _ => Position {
                ms: self.positions.get(track).copied().unwrap_or(0),
                at: Instant::now(),
                moving: false,
            },
        }
    }
}

/// Shows where each track of the duel is.
fn publish(state: &AppState, inner: &Inner) {
    state.ranking.update(|view| {
        if let Some(duel) = &mut view.duel {
            for track in [&mut duel.left, &mut duel.right] {
                track.preview = inner.position(&track.id);
            }
        }
    });
}

/// For the player's life: a track that ends or fails stops the preview
/// (the next play starts it over); the main player starting, or the system
/// pausing or silencing the preview, pauses it; the player dying is
/// forgotten, the next preview makes another.
async fn follow(
    state: AppState,
    mut events: mpsc::UnboundedReceiver<PlayerEvent>,
    mut main: tokio::sync::watch::Receiver<tape_player::PlaybackState>,
) {
    loop {
        tokio::select! {
            event = events.recv() => {
                let (generation, failure) = match event {
                    None => {
                        let mut inner = state.duel_preview.inner.lock().await;
                        inner.player = None;
                        inner.loaded = None;
                        inner.playing = None;
                        publish(&state, &inner);
                        return;
                    }
                    Some(PlayerEvent::Ended { generation, .. }) => (generation, None),
                    Some(PlayerEvent::Failed { generation, reason, .. }) => {
                        (generation, Some(reason))
                    }
                    Some(
                        PlayerEvent::Command(Command::Pause) | PlayerEvent::Interrupted(true),
                    ) => {
                        pause(&state).await;
                        continue;
                    }
                    Some(_) => continue,
                };
                let mut inner = state.duel_preview.inner.lock().await;
                let Some((track, _)) = inner
                    .loaded
                    .take_if(|(_, loaded)| *loaded == generation)
                else {
                    continue;
                };
                inner.playing = None;
                inner.positions.remove(&track);
                publish(&state, &inner);
                if let Some(reason) = failure {
                    state.publish_warning(format!("This track cannot be played: {reason}"));
                }
            }
            changed = main.changed() => {
                if changed.is_err() {
                    return;
                }
                let playing = {
                    let main = main.borrow_and_update();
                    main.status == PlayerState::Playing && !main.interrupted
                };
                if playing {
                    pause(&state).await;
                }
            }
        }
    }
}

/// Pauses the track playing, if one does.
async fn pause(state: &AppState) {
    let mut inner = state.duel_preview.inner.lock().await;
    if inner.playing.is_some() {
        inner.pause();
        publish(state, &inner);
    }
}

/// The session ends: no more sound, and no player.
pub(crate) async fn close(state: &AppState) {
    let mut inner = state.duel_preview.inner.lock().await;
    inner.closed = true;
    if let Some(mut player) = inner.player.take() {
        player.stop();
    }
    inner.loaded = None;
    inner.playing = None;
}

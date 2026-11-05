//! The app's side of playing (ADR 0007): the platform's player, the
//! `Playback` driving it, and what follows `Playback` to publish its state
//! and record listens.

use std::sync::{Arc, Mutex};
use std::time::Instant;

use tape_core::ops::TrackId;
use tape_player::{Playback, PlaybackEvent, PlaybackState, Player, PlayerEvent, PlayerState};
use tokio::sync::{broadcast, mpsc, watch};

use crate::AppError;
use crate::listens::{Listens, Write};
use crate::modes::app::AppState;

/// Makes the platform's player, and the channel it reports on. Called again
/// when the player died (ADR 0007).
pub trait PlayerFactory: Send + Sync {
    fn create(&self) -> Result<(Box<dyn Player>, mpsc::UnboundedReceiver<PlayerEvent>), AppError>;
}

/// The simulated player: nothing is heard. The default of `TapeAppServices`.
pub(crate) struct SimPlayerFactory;

impl PlayerFactory for SimPlayerFactory {
    fn create(&self) -> Result<(Box<dyn Player>, mpsc::UnboundedReceiver<PlayerEvent>), AppError> {
        let (events, receiver) = mpsc::unbounded_channel();
        let (player, _handle) = tape_player::SimPlayer::new(events);
        Ok((Box::new(player), receiver))
    }
}

/// The `Playback` of an open library. It is made when something is first
/// played, and again if its player died.
pub(crate) struct AppPlayer {
    factory: Arc<dyn PlayerFactory>,
    playback: Mutex<Option<Playback>>,
    /// Held while the player and tracklist views are published, so that
    /// the last one published is the newest. Holds the version of the
    /// tracklist last published.
    pub(crate) publishing: tokio::sync::Mutex<u64>,
}

impl AppPlayer {
    pub(crate) fn new(factory: Arc<dyn PlayerFactory>) -> Self {
        Self {
            factory,
            playback: Mutex::new(None),
            publishing: tokio::sync::Mutex::new(u64::MAX),
        }
    }

    /// The `Playback`, if there is one and its player is alive.
    pub(crate) async fn live(&self) -> Option<Playback> {
        let playback = self.current()?;
        (!playback.is_dead().await).then_some(playback)
    }

    /// The `Playback` last made, alive or not (to show its state).
    pub(crate) fn current(&self) -> Option<Playback> {
        self.playback
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// The live `Playback`, or a new one with a new player.
    pub(crate) async fn get_or_create(&self, state: &AppState) -> Result<Playback, AppError> {
        if let Some(playback) = self.live().await {
            return Ok(playback);
        }
        let (player, events) = self.factory.create()?;
        let tracks = Arc::new(crate::playback_source::LibraryTracks {
            library: state.library.clone(),
        });
        let playback = Playback::start(player, events, tracks);
        // Before any command, so that no event is missed. The follower
        // holds no `Playback`: it ends when this one is replaced and gone.
        let (states, events) = (playback.state(), playback.events());
        state.spawn_session_task(
            &tokio::runtime::Handle::current(),
            follow(state.clone(), states, events),
        );
        *self.playback.lock().unwrap_or_else(|e| e.into_inner()) = Some(playback.clone());
        *self.publishing.lock().await = u64::MAX;
        Ok(playback)
    }
}

/// Follows one `Playback` until it is gone: publishes the player and the
/// tracklist when its state changes, shows what went wrong, and records
/// listens.
async fn follow(
    state: AppState,
    mut states: watch::Receiver<PlaybackState>,
    mut events: broadcast::Receiver<PlaybackEvent>,
) {
    let mut listens = Listens::default();
    loop {
        tokio::select! {
            event = events.recv() => match event {
                Ok(PlaybackEvent::Started(track)) => {
                    let duration_ms = duration_ms(&state, track).await;
                    let writes = listens.started(track, duration_ms, Instant::now());
                    write(&state, writes).await;
                }
                Ok(PlaybackEvent::Missing(track)) => {
                    state.publish_last_error(format!(
                        "{} is not on this device",
                        title(&state, track).await
                    ));
                }
                Ok(PlaybackEvent::Failed { track, reason }) => {
                    state.publish_last_error(format!(
                        "cannot play {}: {reason}",
                        title(&state, track).await
                    ));
                }
                Err(broadcast::error::RecvError::Lagged(_)) => {}
                Err(broadcast::error::RecvError::Closed) => break,
            },
            changed = states.changed() => {
                if changed.is_err() {
                    break;
                }
                let (status, interrupted) = {
                    let state = states.borrow_and_update();
                    (state.status, state.interrupted)
                };
                let now = Instant::now();
                let mut writes = listens.interrupted(interrupted, now);
                writes.extend(match status {
                    PlayerState::Playing => {
                        listens.playing(now);
                        Vec::new()
                    }
                    PlayerState::Paused => listens.paused(now),
                    PlayerState::Stopped => listens.stopped(now),
                });
                write(&state, writes).await;
                if let Err(error) = crate::controllers::app::playback::publish(&state).await {
                    state.publish_last_error(error.message);
                }
            }
        }
    }
}

async fn duration_ms(state: &AppState, track: TrackId) -> Option<u64> {
    let track = state.library.catalog.track(&track.into()).await.ok()??;
    track
        .duration_seconds
        .map(|seconds| u64::from(seconds) * 1_000)
}

async fn title(state: &AppState, track: TrackId) -> String {
    match state.library.catalog.track(&track.into()).await {
        Ok(Some(track)) => track.title,
        _ => "a track".to_owned(),
    }
}

async fn write(state: &AppState, writes: Vec<Write>) {
    for write in writes {
        let result = match write {
            Write::Listen(track) => state.library.catalog.record_listen(&track.into(), 1).await,
            Write::ListeningTime(track, seconds) => {
                state
                    .library
                    .catalog
                    .record_listening_time(&track.into(), seconds)
                    .await
            }
        };
        if let Err(error) = result {
            eprintln!("[tape-app] cannot record a listen: {error}");
        }
    }
}

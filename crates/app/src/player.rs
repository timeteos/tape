//! The app's side of playing (ADR 0007): the platform's player, the
//! `Playback` driving it, and what follows `Playback` to publish its state
//! and record listens.

use std::future::Future;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use tape_core::ops::TrackId;
use tape_player::{Playback, PlaybackEvent, PlaybackState, Player, PlayerEvent, PlayerState};
use tokio::sync::{RwLock, RwLockReadGuard, broadcast, mpsc, oneshot, watch};

use crate::AppError;
use crate::listens::{Listens, Write};
use crate::modes::app::AppState;
use crate::runtime::bounded_drain;
#[cfg(test)]
use crate::runtime::drain_before_abort;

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
    session: Mutex<PlayerSession>,
    commands: RwLock<()>,
    /// Held while the player and tracklist views are published, so that
    /// the last one published is the newest. Holds the version of the
    /// tracklist last published.
    pub(crate) publishing: tokio::sync::Mutex<u64>,
}

#[derive(Default)]
struct PlayerSession {
    playback: Option<Playback>,
    accounting: Vec<AccountingSession>,
    closed: bool,
}

struct AccountingSession {
    stop: oneshot::Sender<Instant>,
    finished: oneshot::Receiver<()>,
}

impl AppPlayer {
    pub(crate) fn new(factory: Arc<dyn PlayerFactory>) -> Self {
        Self {
            factory,
            session: Mutex::new(PlayerSession::default()),
            commands: RwLock::new(()),
            publishing: tokio::sync::Mutex::new(u64::MAX),
        }
    }

    /// Held across the whole command, including validation and catalog I/O.
    pub(crate) async fn command_guard(&self) -> Result<PlayerCommand<'_>, AppError> {
        let guard = self.commands.read().await;
        if self
            .session
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .closed
        {
            return Err(AppError::Stale("playback session is closing"));
        }
        Ok(PlayerCommand {
            owner: self,
            _guard: guard,
        })
    }

    /// The `Playback`, if there is one and its player is alive.
    async fn live(&self) -> Option<Playback> {
        let playback = self.current()?;
        (!playback.is_dead().await).then_some(playback)
    }

    /// The `Playback` last made, alive or not (to show its state).
    pub(crate) fn current(&self) -> Option<Playback> {
        self.session
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .playback
            .clone()
    }

    /// No new command and no new `Playback` from now on. Called as soon as
    /// close starts, before waiting for the commands in flight.
    pub(crate) fn reject_new_commands(&self) {
        self.session
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .closed = true;
    }

    /// Flush and drain all players made in this library before its tasks
    /// are aborted. The writer owns the catalog until it finishes. Bounded
    /// by `deadline`, even if a command is stuck in catalog I/O.
    pub(crate) async fn shutdown(&self, deadline: Instant) -> bool {
        // Reserve the last part of the same overall budget for closing Playback
        // even when a command never returns from catalog IO.
        let guard_deadline = deadline - std::time::Duration::from_millis(100);
        let _commands =
            match tokio::time::timeout_at(guard_deadline.into(), self.commands.write()).await {
                Ok(guard) => Some(guard),
                Err(_) => {
                    log::warn!("close deadline reached with a playback command still running");
                    None
                }
            };
        let (playback, accounting) = {
            let mut session = self.session.lock().unwrap_or_else(|e| e.into_inner());
            session.closed = true;
            (
                session.playback.take(),
                std::mem::take(&mut session.accounting),
            )
        };
        let cutoff = Instant::now();
        if playback.is_none() && accounting.is_empty() {
            return true;
        }
        let completions = accounting
            .into_iter()
            .map(|session| {
                let _ = session.stop.send(cutoff);
                session.finished
            })
            .collect::<Vec<_>>();
        if let Some(playback) = playback
            && tokio::time::timeout_at(deadline.into(), playback.close())
                .await
                .is_err()
        {
            log::warn!("close deadline reached while closing playback");
        }
        bounded_drain(deadline, finish_accounting(completions)).await
    }

    /// The live `Playback`, or a new one with a new player.
    async fn get_or_create(&self, state: &AppState) -> Result<Playback, AppError> {
        if let Some(playback) = self.live().await {
            return Ok(playback);
        }
        if self
            .session
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .closed
        {
            return Err(AppError::Stale("playback session is closing"));
        }
        let (player, events) = self.factory.create()?;
        let tracks = Arc::new(crate::playback_source::LibraryTracks {
            library: state.library.clone(),
        });
        let playback = Playback::start(player, events, tracks);
        // Before any command, so that no event is missed. The follower
        // holds no `Playback`: it ends when this one is replaced and gone.
        {
            let mut session = self.session.lock().unwrap_or_else(|e| e.into_inner());
            if session.closed {
                return Err(AppError::Stale("playback session is closing"));
            }
            let (states, events) = (playback.state(), playback.events());
            let (stop, stopping) = oneshot::channel();
            let (finished, completion) = oneshot::channel();
            let (writes, receiver) = mpsc::unbounded_channel();
            let writer_state = state.clone();
            state.spawn_session_task(&tokio::runtime::Handle::current(), async move {
                write_accounting(receiver, |item| write_one(&writer_state, item)).await;
                let _ = finished.send(());
            });
            state.spawn_session_task(
                &tokio::runtime::Handle::current(),
                account(events, states.clone(), writes, Some(stopping), Instant::now),
            );
            state.spawn_session_task(
                &tokio::runtime::Handle::current(),
                follow(state.clone(), states),
            );
            session.playback = Some(playback.clone());
            session.accounting.push(AccountingSession {
                stop,
                finished: completion,
            });
        }
        *self.publishing.lock().await = u64::MAX;
        Ok(playback)
    }
}

/// A playback handle can only be obtained while commands exclude shutdown.
pub(crate) struct PlayerCommand<'a> {
    owner: &'a AppPlayer,
    _guard: RwLockReadGuard<'a, ()>,
}

impl PlayerCommand<'_> {
    pub(crate) async fn live(&self) -> Option<Playback> {
        self.owner.live().await
    }
    pub(crate) async fn get_or_create(&self, state: &AppState) -> Result<Playback, AppError> {
        self.owner.get_or_create(state).await
    }
}

async fn finish_accounting(completions: Vec<oneshot::Receiver<()>>) -> bool {
    let mut successful = true;
    for finished in completions {
        if finished.await.is_err() {
            log::warn!("accounting writer was cancelled before its drain completed");
            successful = false;
        }
    }
    successful
}

/// Publishes UI snapshots independently of the accounting reader and writer.
async fn follow(state: AppState, mut states: watch::Receiver<PlaybackState>) {
    while states.changed().await.is_ok() {
        states.borrow_and_update();
        if let Err(error) = crate::controllers::app::playback::publish(&state).await {
            state.publish_last_error(error);
        }
    }
}

#[derive(Debug, PartialEq)]
enum AccountingWrite {
    Listen(Write),
    Missing(TrackId),
    Failed(TrackId, String),
}

/// The watch is consulted only when recovering from a gap, at the next
/// Started. Otherwise accounting follows only the ordered event stream.
#[derive(Default)]
struct Accounting {
    listens: Listens,
    lagged: bool,
    last_event: Option<Instant>,
}

impl Accounting {
    fn event(
        &mut self,
        event: Result<PlaybackEvent, broadcast::error::RecvError>,
        states: &watch::Receiver<PlaybackState>,
        now: Instant,
    ) -> Vec<AccountingWrite> {
        let pending = match event {
            Err(broadcast::error::RecvError::Lagged(_)) => {
                self.lagged = true;
                self.listens.lagged(self.last_event.unwrap_or(now))
            }
            Err(broadcast::error::RecvError::Closed) => return Vec::new(),
            Ok(PlaybackEvent::Started { track, duration_ms }) => {
                if self.lagged {
                    let state = states.borrow();
                    self.listens.interrupted(state.interrupted, now);
                    self.status(state.status, now);
                    self.lagged = false;
                }
                self.last_event = Some(now);
                self.listens.started(track, duration_ms, now)
            }
            Ok(_) if self.lagged => return Vec::new(),
            Ok(event) => {
                self.last_event = Some(now);
                match event {
                    PlaybackEvent::Status(status) => self.status(status, now),
                    PlaybackEvent::Interrupted(interrupted) => {
                        self.listens.interrupted(interrupted, now)
                    }
                    PlaybackEvent::Missing(track) => return vec![AccountingWrite::Missing(track)],
                    PlaybackEvent::Failed { track, reason } => {
                        return vec![AccountingWrite::Failed(track, reason)];
                    }
                    PlaybackEvent::Started { .. } => unreachable!(),
                }
            }
        };
        pending.into_iter().map(AccountingWrite::Listen).collect()
    }

    fn status(&mut self, status: PlayerState, now: Instant) -> Vec<Write> {
        match status {
            PlayerState::Playing => {
                self.listens.playing(now);
                Vec::new()
            }
            PlayerState::Paused => self.listens.paused(now),
            PlayerState::Stopped => self.listens.stopped(now),
        }
    }

    fn stop(&mut self, now: Instant, writes: &mpsc::UnboundedSender<AccountingWrite>) {
        for write in self.listens.stopped(now) {
            let _ = writes.send(AccountingWrite::Listen(write));
        }
    }
}

/// Never waits for catalog I/O. Shutdown drains already queued events and
/// ends the current play at the close time, then drops the writer's sender.
async fn account(
    mut events: broadcast::Receiver<PlaybackEvent>,
    states: watch::Receiver<PlaybackState>,
    writes: mpsc::UnboundedSender<AccountingWrite>,
    stop: Option<oneshot::Receiver<Instant>>,
    mut now: impl FnMut() -> Instant,
) {
    let mut accounting = Accounting::default();
    let stopping = async move {
        if let Some(stop) = stop
            && let Ok(cutoff) = stop.await
        {
            return cutoff;
        }
        std::future::pending::<Instant>().await
    };
    tokio::pin!(stopping);
    loop {
        let event = tokio::select! {
            biased;
            cutoff = &mut stopping => {
                let queued = events.len();
                for _ in 0..queued {
                    let event = match events.try_recv() {
                        Ok(event) => Ok(event),
                        Err(broadcast::error::TryRecvError::Lagged(n)) => Err(broadcast::error::RecvError::Lagged(n)),
                        Err(_) => break,
                    };
                    for write in accounting.event(event, &states, cutoff) { let _ = writes.send(write); }
                }
                accounting.stop(cutoff, &writes);
                return;
            }
            event = events.recv() => event,
        };
        let at = now();
        if matches!(event, Err(broadcast::error::RecvError::Closed)) {
            accounting.stop(at, &writes);
            return;
        }
        for write in accounting.event(event, &states, at) {
            let _ = writes.send(write);
        }
    }
}

async fn write_accounting<F, Fut>(
    mut writes: mpsc::UnboundedReceiver<AccountingWrite>,
    mut write: F,
) where
    F: FnMut(AccountingWrite) -> Fut,
    Fut: Future<Output = ()>,
{
    while let Some(item) = writes.recv().await {
        write(item).await;
    }
}

async fn write_one(state: &AppState, item: AccountingWrite) {
    match item {
        AccountingWrite::Listen(item) => write(state, vec![item]).await,
        AccountingWrite::Missing(track) => state.publish_last_error(AppError::Failed(format!(
            "{} is not on this device",
            title(state, track).await
        ))),
        AccountingWrite::Failed(track, reason) => state.publish_last_error(AppError::Failed(
            format!("cannot play {}: {reason}", title(state, track).await),
        )),
    }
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
            log::warn!("cannot record a listen: {error}");
        }
    }
}

#[cfg(test)]
mod tests;

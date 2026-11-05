//! The app's side of playing (ADR 0007): the platform's player, the
//! `Playback` driving it, and what follows `Playback` to publish its state
//! and record listens.

use std::future::Future;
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
        let (writes, receiver) = mpsc::unbounded_channel();
        let writer_state = state.clone();
        state.spawn_session_task(&tokio::runtime::Handle::current(), async move {
            write_accounting(receiver, |item| write_one(&writer_state, item)).await;
        });
        state.spawn_session_task(
            &tokio::runtime::Handle::current(),
            account(events, writes, Instant::now),
        );
        state.spawn_session_task(
            &tokio::runtime::Handle::current(),
            follow(state.clone(), states),
        );
        *self.playback.lock().unwrap_or_else(|e| e.into_inner()) = Some(playback.clone());
        *self.publishing.lock().await = u64::MAX;
        Ok(playback)
    }
}

/// Publishes UI snapshots independently of the accounting reader and writer.
async fn follow(state: AppState, mut states: watch::Receiver<PlaybackState>) {
    while states.changed().await.is_ok() {
        states.borrow_and_update();
        if let Err(error) = crate::controllers::app::playback::publish(&state).await {
            state.publish_last_error(error.message);
        }
    }
}

#[derive(Debug, PartialEq)]
enum AccountingWrite {
    Listen(Write),
    Missing(TrackId),
    Failed(TrackId, String),
}

/// This reader never waits for catalog I/O. The event stream is the only
/// source of accounting state; the watch channel is only for the UI.
async fn account(
    mut events: broadcast::Receiver<PlaybackEvent>,
    writes: mpsc::UnboundedSender<AccountingWrite>,
    mut now: impl FnMut() -> Instant,
) {
    let mut listens = Listens::default();
    let mut lagged = false;
    loop {
        let event = events.recv().await;
        let now = now();
        let pending = match event {
            Ok(PlaybackEvent::Started { track, duration_ms }) => {
                if lagged {
                    listens.playing(now);
                    lagged = false;
                }
                listens.started(track, duration_ms, now)
            }
            Ok(PlaybackEvent::Status(status)) => {
                lagged = false;
                match status {
                    PlayerState::Playing => {
                        listens.playing(now);
                        Vec::new()
                    }
                    PlayerState::Paused => listens.paused(now),
                    PlayerState::Stopped => listens.stopped(now),
                }
            }
            Ok(PlaybackEvent::Interrupted(interrupted)) => listens.interrupted(interrupted, now),
            Ok(PlaybackEvent::Missing(track)) => {
                let _ = writes.send(AccountingWrite::Missing(track));
                Vec::new()
            }
            Ok(PlaybackEvent::Failed { track, reason }) => {
                let _ = writes.send(AccountingWrite::Failed(track, reason));
                Vec::new()
            }
            Err(broadcast::error::RecvError::Lagged(_)) => {
                lagged = true;
                listens.lagged();
                Vec::new()
            }
            Err(broadcast::error::RecvError::Closed) => break,
        };
        for write in pending {
            let _ = writes.send(AccountingWrite::Listen(write));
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
        AccountingWrite::Missing(track) => state.publish_last_error(format!(
            "{} is not on this device",
            title(state, track).await
        )),
        AccountingWrite::Failed(track, reason) => state.publish_last_error(format!(
            "cannot play {}: {reason}",
            title(state, track).await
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
            eprintln!("[tape-app] cannot record a listen: {error}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::Duration;
    use tape_core::ops::{DeviceId, OpId};
    use tokio::sync::Semaphore;

    fn track(n: u32) -> TrackId {
        TrackId(OpId::new(DeviceId(1), n))
    }

    async fn blocked_writer(start_during_interruption: bool) {
        let (events, receiver) = broadcast::channel(32);
        let (writes, writer_input) = mpsc::unbounded_channel();
        let seconds = Arc::new(AtomicU64::new(0));
        let received = Arc::new(AtomicU64::new(0));
        let clock = seconds.clone();
        let count = received.clone();
        let origin = Instant::now();
        let reader = tokio::spawn(account(receiver, writes, move || {
            count.fetch_add(1, Ordering::SeqCst);
            origin + Duration::from_secs(clock.load(Ordering::SeqCst))
        }));
        let gate = Arc::new(Semaphore::new(0));
        let writer_gate = gate.clone();
        let (saved, mut output) = mpsc::unbounded_channel();
        let writer = tokio::spawn(write_accounting(writer_input, move |item| {
            let gate = writer_gate.clone();
            let saved = saved.clone();
            async move {
                gate.acquire().await.unwrap().forget();
                saved.send(item).unwrap();
            }
        }));
        async fn send(
            events: &broadcast::Sender<PlaybackEvent>,
            count: &AtomicU64,
            event: PlaybackEvent,
        ) {
            let before = count.load(Ordering::SeqCst);
            events.send(event).unwrap();
            while count.load(Ordering::SeqCst) == before {
                tokio::task::yield_now().await;
            }
            tokio::task::yield_now().await;
        }
        send(
            &events,
            &received,
            PlaybackEvent::Status(PlayerState::Playing),
        )
        .await;
        send(
            &events,
            &received,
            PlaybackEvent::Started {
                track: track(1),
                duration_ms: Some(20_000),
            },
        )
        .await;
        seconds.store(5, Ordering::SeqCst);
        send(&events, &received, PlaybackEvent::Interrupted(true)).await;
        // The writer is blocked on the first five heard seconds. All later
        // transitions must still reach the accounting reader in order.
        if start_during_interruption {
            seconds.store(10, Ordering::SeqCst);
            send(
                &events,
                &received,
                PlaybackEvent::Started {
                    track: track(2),
                    duration_ms: Some(20_000),
                },
            )
            .await;
        }
        seconds.store(100, Ordering::SeqCst);
        send(&events, &received, PlaybackEvent::Interrupted(false)).await;
        seconds.store(103, Ordering::SeqCst);
        send(
            &events,
            &received,
            PlaybackEvent::Status(PlayerState::Paused),
        )
        .await;
        assert!(output.try_recv().is_err());
        drop(events);
        reader.await.unwrap();
        gate.add_permits(10);
        writer.await.unwrap();
        let mut actual = Vec::new();
        while let Some(item) = output.recv().await {
            actual.push(item);
        }
        assert_eq!(
            actual,
            vec![
                AccountingWrite::Listen(Write::ListeningTime(track(1), 5)),
                AccountingWrite::Listen(Write::ListeningTime(
                    track(if start_during_interruption { 2 } else { 1 }),
                    3
                )),
            ]
        );
    }

    #[tokio::test]
    async fn blocked_catalog_writer_cannot_hide_an_interruption() {
        blocked_writer(false).await;
    }

    #[tokio::test]
    async fn start_during_interruption_uses_the_ordered_stream() {
        blocked_writer(true).await;
    }

    #[tokio::test]
    async fn lagged_accounting_waits_for_status_or_started_before_counting() {
        let (events, receiver) = broadcast::channel(2);
        let (writes, mut output) = mpsc::unbounded_channel();
        // Force Lagged before the reader starts. Interruption messages alone
        // cannot restart heard time after the gap.
        events
            .send(PlaybackEvent::Status(PlayerState::Playing))
            .unwrap();
        events.send(PlaybackEvent::Interrupted(true)).unwrap();
        events.send(PlaybackEvent::Interrupted(false)).unwrap();
        drop(events);
        account(receiver, writes, Instant::now).await;
        assert!(output.recv().await.is_none());
    }
}

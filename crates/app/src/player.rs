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
            return Err(AppError::new("playback session is closing"));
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
                    eprintln!(
                        "[tape-app] close deadline reached with a playback command still running"
                    );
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
        if let Some(playback) = playback {
            playback.close().await;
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
            return Err(AppError::new("playback session is closing"));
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
                return Err(AppError::new("playback session is closing"));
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
            eprintln!("[tape-app] accounting writer was cancelled before its drain completed");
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
    use tokio::runtime::Handle;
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
        let reader = tokio::spawn(account(
            receiver,
            watch::channel(PlaybackState::default()).1,
            writes,
            None,
            move || {
                count.fetch_add(1, Ordering::SeqCst);
                origin + Duration::from_secs(clock.load(Ordering::SeqCst))
            },
        ));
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
    async fn lagged_accounting_ignores_status_until_a_start() {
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
        account(
            receiver,
            watch::channel(PlaybackState::default()).1,
            writes,
            None,
            Instant::now,
        )
        .await;
        assert!(output.recv().await.is_none());
    }
    #[test]
    fn lost_start_cannot_charge_another_tracks_time_to_the_old_play() {
        let origin = Instant::now();
        let (_, states) = watch::channel(PlaybackState::default());
        let mut account = Accounting::default();
        let at = |n| origin + Duration::from_secs(n);
        account.event(
            Ok(PlaybackEvent::Status(PlayerState::Playing)),
            &states,
            at(0),
        );
        account.event(
            Ok(PlaybackEvent::Started {
                track: track(1),
                duration_ms: None,
            }),
            &states,
            at(0),
        );
        account.event(Ok(PlaybackEvent::Missing(track(99))), &states, at(5));
        // Started(B) was lost. Only the time before the last read event
        // can belong to A; Pause/Play after the gap must not revive A.
        assert_eq!(
            account.event(
                Err(broadcast::error::RecvError::Lagged(1)),
                &states,
                at(100)
            ),
            vec![AccountingWrite::Listen(Write::ListeningTime(track(1), 5))]
        );
        for (n, status) in [
            (110, PlayerState::Paused),
            (120, PlayerState::Playing),
            (130, PlayerState::Stopped),
        ] {
            assert!(
                account
                    .event(Ok(PlaybackEvent::Status(status)), &states, at(n))
                    .is_empty()
            );
        }
        let (writes, mut output) = mpsc::unbounded_channel();
        account.stop(at(200), &writes);
        assert!(output.try_recv().is_err());
    }

    #[test]
    fn next_start_repairs_lost_interruption_and_intent_from_watch() {
        for status in [PlayerState::Playing, PlayerState::Paused] {
            let origin = Instant::now();
            let at = |n| origin + Duration::from_secs(n);
            let (_, states) = watch::channel(PlaybackState {
                status,
                interrupted: true,
                ..PlaybackState::default()
            });
            let mut account = Accounting::default();
            account.event(Err(broadcast::error::RecvError::Lagged(1)), &states, at(0));
            account.event(
                Ok(PlaybackEvent::Status(PlayerState::Playing)),
                &states,
                at(5),
            );
            assert!(
                account
                    .event(
                        Ok(PlaybackEvent::Started {
                            track: track(2),
                            duration_ms: None
                        }),
                        &states,
                        at(10)
                    )
                    .is_empty()
            );
            assert!(
                account
                    .event(Ok(PlaybackEvent::Interrupted(false)), &states, at(100))
                    .is_empty()
            );
            let actual = account.event(
                Ok(PlaybackEvent::Status(PlayerState::Paused)),
                &states,
                at(103),
            );
            let expected = if status == PlayerState::Playing {
                vec![AccountingWrite::Listen(Write::ListeningTime(track(2), 3))]
            } else {
                vec![]
            };
            assert_eq!(actual, expected);
        }
    }

    #[test]
    fn outside_lag_a_start_never_overrides_the_last_status() {
        let origin = Instant::now();
        let (_, states) = watch::channel(PlaybackState {
            status: PlayerState::Playing,
            ..PlaybackState::default()
        });
        let mut account = Accounting::default();
        account.event(
            Ok(PlaybackEvent::Status(PlayerState::Paused)),
            &states,
            origin,
        );
        account.event(
            Ok(PlaybackEvent::Started {
                track: track(1),
                duration_ms: None,
            }),
            &states,
            origin,
        );
        assert!(
            account
                .event(
                    Ok(PlaybackEvent::Status(PlayerState::Stopped)),
                    &states,
                    origin + Duration::from_secs(100)
                )
                .is_empty()
        );
    }

    async fn close_accounting(paused: bool, stuck: bool) {
        let runtime = Handle::current();
        let (events, receiver) = broadcast::channel(32);
        let (writes, input) = mpsc::unbounded_channel();
        let (stop, stopping) = oneshot::channel();
        let (finished, done) = oneshot::channel();
        let (saved, mut output) = mpsc::unbounded_channel();
        let gate = Arc::new(Semaphore::new(0));
        let writer_gate = gate.clone();
        let writer = tokio::spawn(async move {
            write_accounting(input, move |item| {
                let gate = writer_gate.clone();
                let saved = saved.clone();
                async move {
                    gate.acquire().await.unwrap().forget();
                    saved.send(item).unwrap();
                }
            })
            .await;
            let _ = finished.send(());
        });
        let origin = Instant::now();
        let seconds = Arc::new(AtomicU64::new(0));
        let clock = seconds.clone();
        let count = Arc::new(AtomicU64::new(0));
        let received = count.clone();
        let reader = tokio::spawn(account(
            receiver,
            watch::channel(PlaybackState::default()).1,
            writes,
            Some(stopping),
            move || {
                received.fetch_add(1, Ordering::SeqCst);
                origin + Duration::from_secs(clock.load(Ordering::SeqCst))
            },
        ));
        events
            .send(PlaybackEvent::Status(PlayerState::Playing))
            .unwrap();
        events
            .send(PlaybackEvent::Started {
                track: track(1),
                duration_ms: Some(10_000),
            })
            .unwrap();
        while count.load(Ordering::SeqCst) < 2 {
            tokio::task::yield_now().await;
        }
        seconds.store(5, Ordering::SeqCst);
        if paused {
            events
                .send(PlaybackEvent::Status(PlayerState::Paused))
                .unwrap();
            while count.load(Ordering::SeqCst) < 3 {
                tokio::task::yield_now().await;
            }
        }
        if !stuck {
            tokio::spawn(async move {
                tokio::time::sleep(Duration::from_millis(40)).await;
                gate.add_permits(10);
            });
        }
        assert!(output.try_recv().is_err());
        stop.send(origin + Duration::from_secs(5)).unwrap();
        let before = Instant::now();
        assert_eq!(
            drain_before_abort(&runtime, async move {
                let _ = done.await;
            }),
            !stuck
        );
        assert!(before.elapsed() < Duration::from_secs(4));
        if stuck {
            reader.abort();
            writer.abort();
            assert!(output.try_recv().is_err());
        } else {
            reader.await.unwrap();
            writer.await.unwrap();
            let mut actual = Vec::new();
            while let Some(item) = output.recv().await {
                actual.push(item);
            }
            assert_eq!(
                actual,
                vec![
                    AccountingWrite::Listen(Write::Listen(track(1))),
                    AccountingWrite::Listen(Write::ListeningTime(track(1), 5))
                ]
            );
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 1)]
    async fn close_drains_pending_writes_through_a_slow_writer() {
        close_accounting(true, false).await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 1)]
    async fn close_while_playing_flushes_the_play() {
        close_accounting(false, false).await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 1)]
    async fn stuck_writer_cannot_hold_close_past_the_bound() {
        close_accounting(false, true).await;
    }
    #[tokio::test(flavor = "multi_thread", worker_threads = 1)]
    async fn concurrent_shutdowns_share_the_whole_drain_then_abort() {
        let runtime = Handle::current();
        let tasks = Arc::new(crate::runtime::SessionTasks::default());
        let audio = Arc::new(AppPlayer::new(Arc::new(SimPlayerFactory)));
        let gate = Arc::new(Semaphore::new(0));
        let writer_gate = gate.clone();
        let (writes, input) = mpsc::unbounded_channel();
        let (saved, mut output) = mpsc::unbounded_channel();
        let (finished, completion) = oneshot::channel();
        tasks.spawn(&runtime, async move {
            write_accounting(input, move |item| {
                let gate = writer_gate.clone();
                let saved = saved.clone();
                async move {
                    gate.acquire().await.unwrap().forget();
                    saved.send(item).unwrap();
                }
            })
            .await;
            let _ = finished.send(());
        });
        let expected = vec![
            AccountingWrite::Listen(Write::Listen(track(1))),
            AccountingWrite::Listen(Write::ListeningTime(track(1), 5)),
        ];
        writes
            .send(AccountingWrite::Listen(Write::Listen(track(1))))
            .unwrap();
        writes
            .send(AccountingWrite::Listen(Write::ListeningTime(track(1), 5)))
            .unwrap();
        drop(writes);
        let (stop, _stopping) = oneshot::channel();
        audio
            .session
            .lock()
            .unwrap()
            .accounting
            .push(AccountingSession {
                stop,
                finished: completion,
            });
        let returned = Arc::new(AtomicU64::new(0));
        let drains = Arc::new(AtomicU64::new(0));
        let launch = || {
            let (runtime, tasks, audio, returned, drains) = (
                runtime.clone(),
                tasks.clone(),
                audio.clone(),
                returned.clone(),
                drains.clone(),
            );
            std::thread::spawn(move || {
                let deadline = crate::runtime::close_deadline();
                tasks.shutdown(&runtime, deadline, async move {
                    drains.fetch_add(1, Ordering::SeqCst);
                    audio.shutdown(deadline).await
                });
                returned.fetch_add(1, Ordering::SeqCst);
            })
        };
        let first = launch();
        while !audio.session.lock().unwrap().closed {
            tokio::task::yield_now().await;
        }
        let second = launch();
        tokio::time::sleep(Duration::from_millis(40)).await;
        assert_eq!(returned.load(Ordering::SeqCst), 0);
        assert!(output.try_recv().is_err());
        gate.add_permits(2);
        tokio::task::spawn_blocking(move || {
            first.join().unwrap();
            second.join().unwrap();
        })
        .await
        .unwrap();
        assert_eq!(returned.load(Ordering::SeqCst), 2);
        assert_eq!(drains.load(Ordering::SeqCst), 1);
        let mut actual = Vec::new();
        while let Some(item) = output.recv().await {
            actual.push(item);
        }
        assert_eq!(actual, expected);
    }

    #[tokio::test]
    async fn cancelled_completion_is_failure_and_does_not_skip_healthy_writers() {
        let (cancelled, closed) = oneshot::channel();
        let (healthy, waiting) = oneshot::channel();
        drop(cancelled);
        let drain = tokio::spawn(finish_accounting(vec![closed, waiting]));
        tokio::task::yield_now().await;
        assert!(!drain.is_finished());
        healthy.send(()).unwrap();
        assert!(!drain.await.unwrap());
    }

    #[tokio::test]
    async fn shutdown_waits_for_a_command_holding_a_live_clone_across_an_await() {
        struct EmptyTracks;
        impl tape_player::Tracks for EmptyTracks {
            fn item<'a>(
                &'a self,
                _: TrackId,
            ) -> std::pin::Pin<Box<dyn Future<Output = Option<tape_player::Item>> + Send + 'a>>
            {
                Box::pin(async { None })
            }
        }
        struct RecordingPlayer(Arc<Mutex<Vec<&'static str>>>);
        impl Player for RecordingPlayer {
            fn set_window(&mut self, _: tape_player::Window) {}
            fn play(&mut self) {
                self.0.lock().unwrap().push("play");
            }
            fn pause(&mut self) {}
            fn seek(&mut self, _: u64) {
                self.0.lock().unwrap().push("seek");
            }
            fn stop(&mut self) {
                self.0.lock().unwrap().push("stop");
            }
            fn position_ms(&self) -> u64 {
                0
            }
        }
        let operations = Arc::new(Mutex::new(Vec::new()));
        let (_events, receiver) = mpsc::unbounded_channel();
        let playback = Playback::start(
            Box::new(RecordingPlayer(operations.clone())),
            receiver,
            Arc::new(EmptyTracks),
        );
        let audio = Arc::new(AppPlayer::new(Arc::new(SimPlayerFactory)));
        audio.session.lock().unwrap().playback = Some(playback.clone());
        let (suspended, ready) = oneshot::channel();
        let (resume, resumed) = oneshot::channel();
        let command_audio = audio.clone();
        let command = tokio::spawn(async move {
            let guard = command_audio.command_guard().await.unwrap();
            let playback = guard.live().await.unwrap();
            suspended.send(()).unwrap();
            resumed.await.unwrap();
            playback.command(tape_player::Command::Seek(123)).await;
        });
        ready.await.unwrap();
        let closing_audio = audio.clone();
        let close = tokio::spawn(async move {
            closing_audio
                .shutdown(crate::runtime::close_deadline())
                .await
        });
        tokio::task::yield_now().await;
        assert!(!close.is_finished());
        assert!(!audio.session.lock().unwrap().closed);
        assert!(operations.lock().unwrap().is_empty());
        resume.send(()).unwrap();
        command.await.unwrap();
        assert!(close.await.unwrap());
        assert_eq!(*operations.lock().unwrap(), vec!["seek", "stop"]);
        assert!(audio.command_guard().await.is_err());
        playback.command(tape_player::Command::Seek(999)).await;
        assert_eq!(*operations.lock().unwrap(), vec!["seek", "stop"]);
    }

    /// Records what it is told; never blocks, as the `Player` contract asks.
    struct RecordingPlayer(Arc<Mutex<Vec<&'static str>>>);
    impl Player for RecordingPlayer {
        fn set_window(&mut self, _: tape_player::Window) {
            self.0.lock().unwrap().push("window");
        }
        fn play(&mut self) {
            self.0.lock().unwrap().push("play");
        }
        fn pause(&mut self) {}
        fn seek(&mut self, _: u64) {}
        fn stop(&mut self) {
            self.0.lock().unwrap().push("stop");
        }
        fn position_ms(&self) -> u64 {
            0
        }
    }

    /// A catalog lookup that waits until the test opens the gate.
    struct StuckTracks(Arc<Semaphore>);
    impl tape_player::Tracks for StuckTracks {
        fn item<'a>(
            &'a self,
            track: TrackId,
        ) -> std::pin::Pin<Box<dyn Future<Output = Option<tape_player::Item>> + Send + 'a>>
        {
            Box::pin(async move {
                self.0.acquire().await.unwrap().forget();
                Some(tape_player::Item {
                    id: 0,
                    track,
                    path: "/music/a.flac".into(),
                    title: "A".into(),
                    artist: "B".into(),
                    album: None,
                    cover: None,
                    duration_ms: Some(10_000),
                })
            })
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_command_stuck_in_catalog_io_cannot_hold_close_past_the_deadline() {
        let operations = Arc::new(Mutex::new(Vec::new()));
        let gate = Arc::new(Semaphore::new(0));
        let (_events, receiver) = mpsc::unbounded_channel();
        let playback = Playback::start(
            Box::new(RecordingPlayer(operations.clone())),
            receiver,
            Arc::new(StuckTracks(gate.clone())),
        );
        let audio = Arc::new(AppPlayer::new(Arc::new(SimPlayerFactory)));
        audio.session.lock().unwrap().playback = Some(playback.clone());

        // One command is stuck in the controller's own catalog I/O, holding
        // a live clone, before it reaches Playback.
        let (before, before_ready) = oneshot::channel();
        let (resume, resumed) = oneshot::channel::<()>();
        let before_audio = audio.clone();
        let stuck_before = tokio::spawn(async move {
            let guard = before_audio.command_guard().await.unwrap();
            let playback = guard.live().await.unwrap();
            before.send(()).unwrap();
            let _ = resumed.await;
            playback
                .command(tape_player::Command::PlayTrack(track(2)))
                .await;
        });
        before_ready.await.unwrap();
        // Another is stuck inside Playback, in its catalog lookup, holding
        // Playback's lock.
        let (inside, inside_ready) = oneshot::channel();
        let inside_audio = audio.clone();
        let stuck_inside = tokio::spawn(async move {
            let guard = inside_audio.command_guard().await.unwrap();
            let playback = guard.live().await.unwrap();
            inside.send(()).unwrap();
            playback
                .command(tape_player::Command::PlayTrack(track(1)))
                .await;
        });
        inside_ready.await.unwrap();
        tokio::time::sleep(Duration::from_millis(20)).await;
        // PlayTrack stops the idle player before its lookup.
        assert_eq!(*operations.lock().unwrap(), vec!["stop"]);

        let started = Instant::now();
        let deadline = started + Duration::from_millis(300);
        audio.reject_new_commands();
        audio.shutdown(deadline).await;
        assert!(started.elapsed() < Duration::from_millis(600));
        assert!(playback.is_dead().await);
        assert!(audio.command_guard().await.is_err());

        // Both commands resume after close: neither plays anything.
        gate.add_permits(10);
        resume.send(()).unwrap();
        stuck_inside.await.unwrap();
        stuck_before.await.unwrap();
        // Close stopped it once more; no window, no play after that.
        assert_eq!(*operations.lock().unwrap(), vec!["stop", "stop"]);
    }
}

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
    ) -> std::pin::Pin<Box<dyn Future<Output = Option<tape_player::Item>> + Send + 'a>> {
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

use super::*;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;
use tape_core::ops::{self, DeviceId, OpId};
use tokio::runtime::Handle;
use tokio::sync::Semaphore;

fn track(n: u32) -> ops::TrackId {
    ops::TrackId(OpId::new(DeviceId(1), n))
}

fn play(track: ops::TrackId, seconds: u32) -> Write {
    Write { track, seconds }
}

async fn blocked_writer(start_during_interruption: bool) {
    let (events, receiver) = broadcast::channel(32);
    let (writes, writer_input) = mpsc::unbounded_channel();
    let seconds = Arc::new(AtomicU64::new(0));
    let received = Arc::new(AtomicU64::new(0));
    let clock = seconds.clone();
    let count = received.clone();
    let origin = Instant::now();
    let reader = tokio::spawn(account_loop(
        receiver,
        watch::channel(PlaybackState::default()).1,
        writes,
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
    // Complete one short listen so the writer is blocked on it when the
    // interruption happens on the next track.
    send(
        &events,
        &received,
        PlaybackEvent::Started {
            track: track(0),
            duration_ms: Some(10_000),
        },
    )
    .await;
    seconds.store(5, Ordering::SeqCst);
    send(
        &events,
        &received,
        PlaybackEvent::Started {
            track: track(1),
            duration_ms: Some(20_000),
        },
    )
    .await;
    seconds.store(11, Ordering::SeqCst);
    send(&events, &received, PlaybackEvent::Interrupted(true)).await;
    // The writer is blocked on track(0). All later transitions must still
    // reach the accounting reader in order.
    if start_during_interruption {
        seconds.store(15, Ordering::SeqCst);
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
    seconds.store(
        if start_during_interruption { 112 } else { 106 },
        Ordering::SeqCst,
    );
    send(
        &events,
        &received,
        PlaybackEvent::Status(PlayerState::Stopped),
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
            play(track(0), 5),
            play(track(if start_during_interruption { 2 } else { 1 }), 12),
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
    account_loop(
        receiver,
        watch::channel(PlaybackState::default()).1,
        writes,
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
            duration_ms: Some(10_000),
        }),
        &states,
        at(0),
    );
    assert!(
        account
            .event(Ok(PlaybackEvent::Missing(track(99))), &states, at(5))
            .is_none()
    );
    // Started(B) was lost. Only the time before the last read event
    // can belong to A; Pause/Play after the gap must not revive A.
    assert_eq!(
        account.event(
            Err(broadcast::error::RecvError::Lagged(1)),
            &states,
            at(100),
        ),
        Some(play(track(1), 5))
    );
    for (n, status) in [
        (110, PlayerState::Paused),
        (120, PlayerState::Playing),
        (130, PlayerState::Stopped),
    ] {
        assert!(
            account
                .event(Ok(PlaybackEvent::Status(status)), &states, at(n))
                .is_none()
        );
    }
    // Stopped after the gap writes nothing: the play already ended.
    let mut stopped = Accounting::default();
    let _ = stopped.listens.stopped(at(200));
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
                        duration_ms: Some(6_000)
                    }),
                    &states,
                    at(10)
                )
                .is_none()
        );
        assert!(
            account
                .event(Ok(PlaybackEvent::Interrupted(false)), &states, at(100))
                .is_none()
        );
        let actual = account.event(
            Ok(PlaybackEvent::Status(PlayerState::Stopped)),
            &states,
            at(103),
        );
        let expected = if status == PlayerState::Playing {
            Some(play(track(2), 3))
        } else {
            None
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
            .is_none()
    );
}

#[test]
fn problems_do_not_write_listens() {
    let origin = Instant::now();
    let (_, states) = watch::channel(PlaybackState::default());
    let mut account = Accounting::default();
    for event in [
        PlaybackEvent::Missing(track(1)),
        PlaybackEvent::Failed {
            track: track(1),
            reason: "broken".to_owned(),
        },
        PlaybackEvent::Error("no player".to_owned()),
    ] {
        assert!(account.event(Ok(event), &states, origin).is_none());
    }
}

async fn close_accounting(paused: bool, stuck: bool) {
    let runtime = Handle::current();
    let (events, receiver) = broadcast::channel(32);
    let (writes, input) = mpsc::unbounded_channel();
    let (finished, done) = tokio::sync::oneshot::channel();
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
    let reader = tokio::spawn(account_loop(
        receiver,
        watch::channel(PlaybackState::default()).1,
        writes,
        move || {
            let at = origin + Duration::from_secs(clock.load(Ordering::SeqCst));
            received.fetch_add(1, Ordering::SeqCst);
            at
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
    // Close ends the stream, as dropping the sender does.
    drop(events);
    let before = Instant::now();
    assert_eq!(
        crate::runtime::drain_before_abort(&runtime, async move {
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
        assert_eq!(actual, vec![play(track(1), 5)]);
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
    let gate = Arc::new(Semaphore::new(0));
    let writer_gate = gate.clone();
    let (writes, input) = mpsc::unbounded_channel();
    let (saved, mut output) = mpsc::unbounded_channel();
    let (finished, completion) = tokio::sync::oneshot::channel();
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
    let expected = vec![play(track(1), 0), play(track(1), 5)];
    writes.send(play(track(1), 0)).unwrap();
    writes.send(play(track(1), 5)).unwrap();
    drop(writes);
    let returned = Arc::new(AtomicU64::new(0));
    let drains = Arc::new(AtomicU64::new(0));
    let completion = Arc::new(std::sync::Mutex::new(Some(completion)));
    let launch = || {
        let (runtime, tasks, returned, drains, completion) = (
            runtime.clone(),
            tasks.clone(),
            returned.clone(),
            drains.clone(),
            completion.clone(),
        );
        std::thread::spawn(move || {
            let deadline = crate::runtime::close_deadline();
            tasks.shutdown(&runtime, deadline, async move {
                drains.fetch_add(1, Ordering::SeqCst);
                let completion = completion.lock().unwrap().take();
                match completion {
                    None => true,
                    Some(completion) => {
                        crate::runtime::bounded_drain(
                            deadline,
                            async move { completion.await.is_ok() },
                        )
                        .await
                    }
                }
            });
            returned.fetch_add(1, Ordering::SeqCst);
        })
    };
    // The second shutdown joins the first one's drain instead of starting
    // its own: only one drain runs for both callers.
    let first = launch();
    std::thread::sleep(Duration::from_millis(20));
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

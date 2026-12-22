use super::*;
use crate::Item;
use std::{path::PathBuf, time::Instant};
use tape_core::ops::{DeviceId, OpId, TrackId};

fn item(id: u64) -> Item {
    Item {
        id,
        track: TrackId(OpId::new(DeviceId(1), 1)),
        path: PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../import-export/tests/fixtures/sine.flac"),
        title: String::new(),
        artist: String::new(),
        album: None,
        cover: None,
        duration_ms: Some(1000),
        gain: 1.0,
    }
}
fn idle() -> watch::Receiver<Vec<Speaker>> {
    OutputSelection::default().subscribe_speakers()
}
fn wait(mut condition: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(3);
    while !condition() {
        assert!(Instant::now() < deadline, "worker timed out");
        thread::sleep(Duration::from_millis(2));
    }
}
#[test]
fn callback_gate_is_released_on_unwind() {
    let gate = AtomicU8::new(0);
    let panic = catch_unwind(|| {
        let _guard = CallbackGate::acquire(&gate).unwrap();
        panic!("injected gate panic");
    });
    assert!(panic.is_err());
    assert_eq!(
        gate.compare_exchange(0, 2, Ordering::Acquire, Ordering::Relaxed),
        Ok(0),
        "worker must be able to acquire the gate after a callback panic"
    );
}

#[test]
fn callback_panic_silences_the_buffer_and_pauses_the_worker() {
    struct TestStream(Arc<AtomicBool>);
    impl Drop for TestStream {
        fn drop(&mut self) {
            self.0.store(true, Ordering::Release);
        }
    }
    let shared = Arc::new(Shared::default());
    let closed = Arc::new(AtomicBool::new(false));
    let (producer, mut consumer) = rtrb::RingBuffer::new(48_000);
    let (commands, receiver) = mpsc::channel();
    let (events, mut received) = tokio::sync::mpsc::unbounded_channel();
    let state = shared.clone();
    let stream = TestStream(closed.clone());
    let worker = thread::spawn(move || {
        run(
            receiver,
            (stream, producer, 48_000, 2),
            state,
            events,
            idle(),
            |_| Err("no test device".into()),
        )
    });
    shared.playing.store(true, Ordering::Release);
    shared.panic_in_callback.store(true, Ordering::Release);
    let mut output = [1.0f32; 512];
    render(&mut output, &mut consumer, &shared);
    assert_eq!(output, [0.0; 512]);
    assert!(!shared.playing.load(Ordering::Acquire));
    assert_eq!(shared.gate.load(Ordering::Acquire), 0);
    wait(|| {
        received
            .try_recv()
            .is_ok_and(|event| event == PlayerEvent::Command(crate::Command::Pause))
    });
    assert!(closed.load(Ordering::Acquire));
    // A new command must still be handled, rather than spinning on the gate.
    commands.send(Command::Stop).unwrap();
    commands.send(Command::EndWorker { panic: false }).unwrap();
    wait(|| worker.is_finished());
    worker.join().unwrap();
    assert!(received.is_closed());
}

#[tokio::test]
async fn worker_exit_closes_events_while_the_player_is_alive() {
    for panic in [false, true] {
        let shared = Arc::new(Shared::default());
        let (producer, _consumer) = rtrb::RingBuffer::new(48_000);
        let (commands, receiver) = mpsc::channel();
        let (events, mut received) = tokio::sync::mpsc::unbounded_channel();
        let state = shared.clone();
        let worker = thread::spawn(move || {
            run(
                receiver,
                ((), producer, 48_000, 2),
                state,
                events,
                idle(),
                |_| Err("no test device".into()),
            )
        });
        let mut player = DesktopPlayer { commands, shared };
        player.send(Command::EndWorker { panic });
        let closed = tokio::time::timeout(Duration::from_secs(3), received.recv()).await;
        assert_eq!(closed, Ok(None), "worker exit must close the event channel");
        assert_eq!(worker.join().is_err(), panic);
        // A live handle and callback state must not keep the events open.
        // Commands to the dead worker are intentionally ignored.
        player.play();
        player.pause();
        player.seek(500);
        player.stop();
        player.set_window(Window {
            seq: 1,
            generation: 1,
            items: vec![item(1)],
            current: 0,
            if_playing: None,
        });
        assert!(received.is_closed());
    }
}

#[test]
fn device_loss_reopens_on_play_and_restores_the_consumed_cursor() {
    struct TestStream(Arc<AtomicBool>);
    impl Drop for TestStream {
        fn drop(&mut self) {
            self.0.store(true, Ordering::Release);
        }
    }
    let shared = Arc::new(Shared::default());
    let closed = Arc::new(AtomicBool::new(false));
    let attempts = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let (producer, mut consumer) = rtrb::RingBuffer::new(48_000);
    let (sender, receiver) = mpsc::channel();
    let (events, mut received) = tokio::sync::mpsc::unbounded_channel();
    let (replacement_tx, replacement_rx) = mpsc::channel();
    let state = shared.clone();
    let initial = TestStream(closed.clone());
    let opened = attempts.clone();
    let worker = thread::spawn(move || {
        run(
            receiver,
            (initial, producer, 48_000, 2),
            state,
            events,
            idle(),
            move |_| {
                if opened.fetch_add(1, Ordering::AcqRel) == 0 {
                    return Err("device still disconnected".into());
                }
                let (producer, consumer) = rtrb::RingBuffer::new(12_000);
                replacement_tx.send(consumer).unwrap();
                Ok((
                    TestStream(Arc::new(AtomicBool::new(false))),
                    producer,
                    24_000,
                    1,
                ))
            },
        )
    });
    sender
        .send(Command::Window(Window {
            seq: 1,
            generation: 7,
            items: vec![item(1)],
            current: 0,
            if_playing: None,
        }))
        .unwrap();
    sender.send(Command::Play).unwrap();
    wait(|| consumer.slots() >= 512 && shared.playing.load(Ordering::Acquire));
    render(&mut [0.0f32; 512], &mut consumer, &shared);
    wait(|| {
        received.try_recv().is_ok_and(|event| {
            event
                == PlayerEvent::Started {
                    id: 1,
                    generation: 7,
                }
        })
    });
    let position = shared.position.load(Ordering::Acquire);
    shared.error.store(true, Ordering::Release);
    wait(|| {
        received
            .try_recv()
            .is_ok_and(|event| event == PlayerEvent::Command(crate::Command::Pause))
    });
    assert!(closed.load(Ordering::Acquire));
    assert!(!shared.playing.load(Ordering::Acquire));
    assert_eq!(attempts.load(Ordering::Acquire), 0);
    assert_eq!(shared.position.load(Ordering::Acquire), position);
    sender.send(Command::Play).unwrap();
    wait(|| {
        received
            .try_recv()
            .is_ok_and(|event| event == PlayerEvent::Command(crate::Command::Pause))
    });
    assert_eq!(attempts.load(Ordering::Acquire), 1);
    assert!(!shared.playing.load(Ordering::Acquire));
    sender.send(Command::Play).unwrap();
    let mut replacement = replacement_rx.recv_timeout(Duration::from_secs(3)).unwrap();
    wait(|| replacement.slots() >= 240 && shared.playing.load(Ordering::Acquire));
    render(&mut [0.0f32; 240], &mut replacement, &shared);
    let resumed = shared.position.load(Ordering::Acquire);
    assert!(
        resumed.abs_diff(position + 10) <= 1,
        "resume must use consumption, not the decoder's queued position"
    );
    sender.send(Command::Pause).unwrap();
    wait(|| !shared.playing.load(Ordering::Acquire));
    while let Ok(event) = received.try_recv() {
        assert!(!matches!(
            event,
            PlayerEvent::Started { .. } | PlayerEvent::Failed { .. }
        ));
    }
    drop(sender);
    worker.join().unwrap();
}

#[test]
fn restoring_a_queued_occurrence_reopens_its_decoder() {
    let mut engine = Engine::new(48_000, 2);
    engine.set_window(Window {
        seq: 1,
        generation: 1,
        items: vec![item(1), item(2)],
        current: 0,
        if_playing: None,
    });
    assert_eq!(
        engine.pop_event(),
        Some(PlayerEvent::Window {
            seq: 1,
            applied: true
        })
    );
    let mut track = vec![0.0; 96_000];
    assert_eq!(engine.fill(&mut track), track.len());
    engine.pop_event();
    assert_eq!(engine.fill(&mut [0.0; 512]), 512);
    assert_eq!(engine.id(), Some(2));
    // The producer moved on, but the sink still holds the end of item 1.
    // Replacing its upcoming items must resume after those queued frames.
    engine.restore((Some(0), 48_000 - 256, true));
    engine.set_window(Window {
        seq: 1,
        generation: 2,
        items: vec![item(1), item(3)],
        current: 0,
        if_playing: Some(1),
    });
    assert_eq!(
        engine.pop_event(),
        Some(PlayerEvent::Window {
            seq: 1,
            applied: true
        })
    );
    let mut block = [0.0; 512];
    assert!(engine.fill(&mut block) > 0);
    assert_eq!(engine.id(), Some(1));
    assert!(engine.pop_event().is_none());
    // Source timestamps can round the seek by one output frame.
    while engine.id() == Some(1) {
        assert!(engine.fill(&mut block) > 0);
    }
    assert_eq!(
        engine.pop_event(),
        Some(PlayerEvent::Started {
            id: 3,
            generation: 2
        })
    );
    assert!(engine.buffered_samples() < 48_000 * 4);
}

#[test]
fn consumption_drives_events_and_refill_checks() {
    let shared = Arc::new(Shared::default());
    let (producer, mut consumer) = rtrb::RingBuffer::new(48_000);
    let (sender, receiver) = mpsc::channel();
    let (events, mut received) = tokio::sync::mpsc::unbounded_channel();
    let state = shared.clone();
    let worker = thread::spawn(move || {
        run(
            receiver,
            ((), producer, 48_000, 2),
            state,
            events,
            idle(),
            |_| Err("no test device".into()),
        )
    });
    sender
        .send(Command::Window(Window {
            seq: 1,
            generation: 1,
            items: vec![item(1), item(2)],
            current: 0,
            if_playing: None,
        }))
        .unwrap();
    wait(|| consumer.slots() >= 512);
    assert_eq!(
        received.try_recv(),
        Ok(PlayerEvent::Window {
            seq: 1,
            applied: true
        })
    );
    assert!(
        received.try_recv().is_err(),
        "buffering must not report Started"
    );
    sender
        .send(Command::Window(Window {
            seq: 2,
            generation: 2,
            items: vec![item(1), item(2)],
            current: 0,
            if_playing: Some(1),
        }))
        .unwrap();
    sender.send(Command::Play).unwrap();
    wait(|| shared.playing.load(Ordering::Acquire));
    assert_eq!(
        received.try_recv(),
        Ok(PlayerEvent::Window {
            seq: 2,
            applied: true
        })
    );
    let mut out = [0.0f32; 512];
    render(&mut out, &mut consumer, &shared);
    wait(|| {
        received.try_recv().is_ok_and(|e| {
            e == PlayerEvent::Started {
                id: 1,
                generation: 2,
            }
        })
    });
    // Consume until the callback is on occurrence 2, then send a stale
    // refill before the worker necessarily observes that boundary.
    let mut previous = shared.position.load(Ordering::Acquire);
    wait(|| {
        render(&mut out, &mut consumer, &shared);
        let position = shared.position.load(Ordering::Acquire);
        let crossed = position < previous;
        previous = position;
        crossed
    });
    sender
        .send(Command::Window(Window {
            seq: 3,
            generation: 3,
            items: vec![item(1), item(3)],
            current: 0,
            if_playing: Some(1),
        }))
        .unwrap();
    wait(|| {
        received.try_recv().is_ok_and(|e| {
            e == PlayerEvent::Started {
                id: 2,
                generation: 2,
            }
        })
    });
    wait(|| {
        received.try_recv().is_ok_and(|event| {
            event
                == PlayerEvent::Window {
                    seq: 3,
                    applied: false,
                }
        })
    });
    let mut ended = false;
    wait(|| {
        render(&mut out, &mut consumer, &shared);
        while let Ok(event) = received.try_recv() {
            assert_ne!(
                event,
                PlayerEvent::Started {
                    id: 3,
                    generation: 2
                }
            );
            ended |= event
                == PlayerEvent::Ended {
                    id: 2,
                    generation: 2,
                };
        }
        ended
    });
    drop(sender);
    worker.join().unwrap();
}

#[tokio::test]
async fn playback_with_desktop_worker_repeats_one_track() {
    use crate::{Playback, PlaybackEvent, PlayerFactory, Repeat, Tracks};
    use std::pin::Pin;
    use std::sync::Mutex;

    struct TestTracks;
    impl Tracks for TestTracks {
        fn item<'a>(
            &'a self,
            track: TrackId,
        ) -> Pin<Box<dyn std::future::Future<Output = Option<Item>> + Send + 'a>> {
            Box::pin(async move {
                let mut item = item(0);
                item.track = track;
                Some(item)
            })
        }
    }

    struct TestFactory {
        shared: Arc<Shared>,
        consumer: Mutex<Option<rtrb::Consumer<Sample>>>,
        worker: Mutex<Option<thread::JoinHandle<()>>>,
    }
    impl PlayerFactory for TestFactory {
        fn create(&self) -> Result<crate::NewPlayer, String> {
            let (producer, consumer) = rtrb::RingBuffer::new(48_000);
            let (commands, receiver) = mpsc::channel();
            let (events_tx, events_rx) = tokio::sync::mpsc::unbounded_channel();
            let state = self.shared.clone();
            let handle = thread::spawn(move || {
                run(
                    receiver,
                    ((), producer, 48_000, 2),
                    state,
                    events_tx,
                    idle(),
                    |_| Err("no test device".into()),
                )
            });
            *self.consumer.lock().unwrap() = Some(consumer);
            *self.worker.lock().unwrap() = Some(handle);
            Ok((
                Box::new(DesktopPlayer {
                    commands,
                    shared: self.shared.clone(),
                }),
                events_rx,
            ))
        }
    }

    let shared = Arc::new(Shared::default());
    let factory = Arc::new(TestFactory {
        shared: shared.clone(),
        consumer: Mutex::new(None),
        worker: Mutex::new(None),
    });
    let playback = Playback::new(factory.clone(), Arc::new(TestTracks));
    let mut events = playback.events();
    let t1 = TrackId(OpId::new(DeviceId(1), 1));
    let t2 = TrackId(OpId::new(DeviceId(1), 2));
    // Start on the last track (head = 1) with Repeat::One toggled mid-track, then seek near EOF.
    playback
        .command(crate::Command::PlayList {
            tracks: vec![t1, t2],
            start: 1,
            shuffle: None,
        })
        .await;
    let mut consumer = factory.consumer.lock().unwrap().take().unwrap();
    wait(|| consumer.slots() >= 1024 && shared.playing.load(Ordering::Acquire));

    let mut out = [0.0f32; 512];
    render(&mut out, &mut consumer, &shared);
    // Switch to Repeat::All then Repeat::One mid-track (as the desktop UI cycles).
    playback
        .command(crate::Command::SetRepeat(Repeat::All))
        .await;
    playback
        .command(crate::Command::SetRepeat(Repeat::One))
        .await;
    playback.command(crate::Command::Seek(950)).await;

    let mut started = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(5);
    while started.len() < 4 && Instant::now() < deadline {
        render(&mut out, &mut consumer, &shared);
        tokio::task::yield_now().await;
        while let Ok(ev) = events.try_recv() {
            if let PlaybackEvent::Started { track, .. } = ev {
                started.push(track);
            }
        }
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
    playback.close().await;
    if let Some(worker) = factory.worker.lock().unwrap().take() {
        worker.join().unwrap();
    }
    assert_eq!(started, vec![t2, t2, t2, t2], "expected t2 to repeat");
}

struct Switching {
    commands: mpsc::Sender<Command>,
    shared: Arc<Shared>,
    selection: OutputSelection,
    consumer: rtrb::Consumer<Sample>,
    closed: Arc<AtomicBool>,
    targets: Arc<std::sync::Mutex<Vec<Vec<Speaker>>>>,
    replacements: mpsc::Receiver<rtrb::Consumer<Sample>>,
    events: tokio::sync::mpsc::UnboundedReceiver<PlayerEvent>,
    worker: thread::JoinHandle<()>,
}
fn speaker(name: &str) -> Speaker {
    Speaker {
        id: SpeakerId(name.into()),
        name: name.into(),
        address: "127.0.0.1:7000".parse().unwrap(),
    }
}
/// A worker playing item 1 on its first output, which `selection` can switch.
fn playing_worker(reopens: bool) -> Switching {
    struct TestStream(Arc<AtomicBool>);
    impl Drop for TestStream {
        fn drop(&mut self) {
            self.0.store(true, Ordering::Release);
        }
    }
    let shared = Arc::new(Shared::default());
    let closed = Arc::new(AtomicBool::new(false));
    let targets = Arc::new(std::sync::Mutex::new(Vec::new()));
    let selection = OutputSelection::default();
    let (producer, mut consumer) = rtrb::RingBuffer::new(48_000);
    let (commands, receiver) = mpsc::channel();
    let (events, mut received) = tokio::sync::mpsc::unbounded_channel();
    let (replacement_tx, replacements) = mpsc::channel();
    let state = shared.clone();
    let initial = TestStream(closed.clone());
    let seen = targets.clone();
    let receiver_selection = selection.subscribe_speakers();
    let worker = thread::spawn(move || {
        run(
            receiver,
            (initial, producer, 48_000, 2),
            state,
            events,
            receiver_selection,
            move |speakers| {
                seen.lock().unwrap().push(speakers.to_vec());
                if !reopens {
                    return Err("output gone".into());
                }
                let (producer, consumer) = rtrb::RingBuffer::new(48_000);
                replacement_tx.send(consumer).unwrap();
                Ok((
                    TestStream(Arc::new(AtomicBool::new(false))),
                    producer,
                    48_000,
                    2,
                ))
            },
        )
    });
    commands
        .send(Command::Window(Window {
            seq: 1,
            generation: 7,
            items: vec![item(1)],
            current: 0,
            if_playing: None,
        }))
        .unwrap();
    commands.send(Command::Play).unwrap();
    wait(|| consumer.slots() >= 512 && shared.playing.load(Ordering::Acquire));
    render(&mut [0.0f32; 512], &mut consumer, &shared);
    wait(|| {
        received.try_recv().is_ok_and(|event| {
            event
                == PlayerEvent::Started {
                    id: 1,
                    generation: 7,
                }
        })
    });
    Switching {
        commands,
        shared,
        selection,
        consumer,
        closed,
        targets,
        replacements,
        events: received,
        worker,
    }
}
fn pause_events(events: &mut tokio::sync::mpsc::UnboundedReceiver<PlayerEvent>) -> usize {
    let mut pauses = 0;
    while let Ok(event) = events.try_recv() {
        pauses += usize::from(event == PlayerEvent::Command(crate::Command::Pause));
    }
    pauses
}

#[test]
fn switching_output_while_playing_reopens_at_once_and_keeps_the_position() {
    let mut w = playing_worker(true);
    let position = w.shared.position.load(Ordering::Acquire);
    w.selection.toggle(speaker("sink-a"));
    let mut replacement = w.replacements.recv_timeout(Duration::from_secs(3)).unwrap();
    assert!(w.closed.load(Ordering::Acquire));
    assert_eq!(*w.targets.lock().unwrap(), [vec![speaker("sink-a")]]);
    wait(|| replacement.slots() >= 240 && w.shared.playing.load(Ordering::Acquire));
    render(&mut [0.0f32; 240], &mut replacement, &w.shared);
    let resumed = w.shared.position.load(Ordering::Acquire);
    assert!(resumed >= position && resumed <= position + 10);
    assert_eq!(pause_events(&mut w.events), 0);
    drop(w.commands);
    w.worker.join().unwrap();
}

#[test]
fn switching_output_while_paused_reopens_on_play() {
    let mut w = playing_worker(true);
    w.commands.send(Command::Pause).unwrap();
    wait(|| !w.shared.playing.load(Ordering::Acquire));
    w.selection.toggle(speaker("sink-b"));
    wait(|| w.closed.load(Ordering::Acquire));
    assert!(w.targets.lock().unwrap().is_empty());
    w.commands.send(Command::Play).unwrap();
    let _replacement = w.replacements.recv_timeout(Duration::from_secs(3)).unwrap();
    assert_eq!(*w.targets.lock().unwrap(), [vec![speaker("sink-b")]]);
    wait(|| w.shared.playing.load(Ordering::Acquire));
    assert_eq!(pause_events(&mut w.events), 0);
    drop((w.commands, w.consumer));
    w.worker.join().unwrap();
}

#[test]
fn failing_to_reopen_after_a_switch_pauses() {
    let mut w = playing_worker(false);
    w.selection.toggle(speaker("sink-c"));
    wait(|| {
        w.events
            .try_recv()
            .is_ok_and(|event| event == PlayerEvent::Command(crate::Command::Pause))
    });
    assert!(!w.shared.playing.load(Ordering::Acquire));
    assert_eq!(w.targets.lock().unwrap().len(), 1);
    drop((w.commands, w.consumer));
    w.worker.join().unwrap();
}

#[test]
fn paused_window_switch_resets_position_before_window_ack() {
    let mut w = playing_worker(true);
    assert!(w.shared.position.load(Ordering::Acquire) > 0);
    w.commands.send(Command::Pause).unwrap();
    wait(|| !w.shared.playing.load(Ordering::Acquire));
    w.shared
        .position_at_window_ack
        .store(u64::MAX, Ordering::Release);
    w.commands
        .send(Command::Window(Window {
            seq: 2,
            generation: 2,
            items: vec![item(2)],
            current: 0,
            if_playing: None,
        }))
        .unwrap();
    wait(|| {
        w.events.try_recv().is_ok_and(|event| {
            event
                == PlayerEvent::Window {
                    seq: 2,
                    applied: true,
                }
        })
    });
    assert_eq!(w.shared.position_at_window_ack.load(Ordering::Acquire), 0);
    assert_eq!(w.shared.position.load(Ordering::Acquire), 0);
    drop((w.commands, w.consumer));
    w.worker.join().unwrap();
}

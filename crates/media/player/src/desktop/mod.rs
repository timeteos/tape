//! Desktop output and a device-free decoding engine.
mod decode;
mod engine;
mod mix;
pub use engine::Engine;

use crate::{Player, PlayerEvent, PlayerEvents, PlayerState, Window};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use std::{
    collections::VecDeque,
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering},
        mpsc,
    },
    thread,
    time::Duration,
};

#[derive(Clone, Copy)]
struct Sample {
    value: f32,
    generation: u64,
    serial: u64,
    position: u64,
}
#[derive(Default)]
struct Shared {
    #[cfg(test)]
    panic_in_callback: AtomicBool,
    generation: AtomicU64,
    gate: AtomicU8,
    playing: AtomicBool,
    consumed: AtomicU64,
    position: AtomicU64,
    error: AtomicBool,
    skip_start: AtomicU64,
    skip_end: AtomicU64,
}
enum Command {
    Window(Window),
    Play,
    Pause,
    Seek(u64),
    Stop,
    #[cfg(test)]
    EndWorker {
        panic: bool,
    },
}

/// A desktop player. Commands return before decoding or device work starts.
/// Dropping it closes the command channel; the worker then releases the stream.
/// Only the worker owns the event sender. Its exit closes the event channel
/// even if this handle or the callback's shared state is still alive.
pub struct DesktopPlayer {
    commands: mpsc::Sender<Command>,
    shared: Arc<Shared>,
}
impl DesktopPlayer {
    /// Opens the default device. Fails if it has no usable output configuration.
    pub fn new(events: PlayerEvents) -> Result<Self, String> {
        let (commands, receiver) = mpsc::channel();
        let shared = Arc::new(Shared::default());
        let state = shared.clone();
        let (ready, opened) = mpsc::sync_channel(1);
        thread::Builder::new()
            .name("tape-audio".into())
            .spawn(move || {
                let result = open_stream(state.clone());
                match result {
                    Ok((stream, producer, rate, channels)) => {
                        if ready.send(Ok(())).is_ok() {
                            let reopening = state.clone();
                            run(
                                receiver,
                                (stream, producer, rate, channels),
                                state,
                                events,
                                move || open_stream(reopening.clone()),
                            );
                        }
                    }
                    Err(error) => {
                        let _ = ready.send(Err(error));
                    }
                }
            })
            .map_err(|e| e.to_string())?;
        opened.recv().map_err(|e| e.to_string())??;
        Ok(Self { commands, shared })
    }
    fn send(&self, command: Command) {
        let _ = self.commands.send(command);
    }
}
impl Player for DesktopPlayer {
    fn set_window(&mut self, window: Window) {
        self.send(Command::Window(window));
    }
    fn play(&mut self) {
        self.send(Command::Play);
    }
    fn pause(&mut self) {
        self.shared.playing.store(false, Ordering::SeqCst);
        self.send(Command::Pause);
    }
    fn seek(&mut self, ms: u64) {
        self.send(Command::Seek(ms));
    }
    fn stop(&mut self) {
        self.shared.playing.store(false, Ordering::SeqCst);
        self.send(Command::Stop);
    }
    fn position_ms(&self) -> u64 {
        self.shared.position.load(Ordering::Acquire)
    }
}

type Output<S = cpal::Stream> = (S, rtrb::Producer<Sample>, u32, usize);
fn open_stream(shared: Arc<Shared>) -> Result<Output, String> {
    let device = cpal::default_host()
        .default_output_device()
        .ok_or("no default output device")?;
    let config = device.default_output_config().map_err(|e| e.to_string())?;
    let rate = config.sample_rate();
    let channels = usize::from(config.channels());
    let (producer, consumer) = rtrb::RingBuffer::new(rate as usize * channels / 2);
    let format = config.sample_format();
    let config = config.into();
    let stream = match format {
        cpal::SampleFormat::F32 => build::<f32>(&device, config, consumer, shared),
        cpal::SampleFormat::F64 => build::<f64>(&device, config, consumer, shared),
        cpal::SampleFormat::I8 => build::<i8>(&device, config, consumer, shared),
        cpal::SampleFormat::I16 => build::<i16>(&device, config, consumer, shared),
        cpal::SampleFormat::I32 => build::<i32>(&device, config, consumer, shared),
        cpal::SampleFormat::I64 => build::<i64>(&device, config, consumer, shared),
        cpal::SampleFormat::U8 => build::<u8>(&device, config, consumer, shared),
        cpal::SampleFormat::U16 => build::<u16>(&device, config, consumer, shared),
        cpal::SampleFormat::U32 => build::<u32>(&device, config, consumer, shared),
        cpal::SampleFormat::U64 => build::<u64>(&device, config, consumer, shared),
        _ => return Err(format!("unsupported output sample format: {format}")),
    }
    .map_err(|e| e.to_string())?;
    stream.play().map_err(|e| e.to_string())?;
    Ok((stream, producer, rate, channels))
}
fn build<T: cpal::SizedSample + cpal::FromSample<f32>>(
    device: &cpal::Device,
    config: cpal::StreamConfig,
    mut consumer: rtrb::Consumer<Sample>,
    shared: Arc<Shared>,
) -> Result<cpal::Stream, cpal::Error> {
    let errors = shared.clone();
    device.build_output_stream(
        config,
        move |out: &mut [T], _| {
            render(out, &mut consumer, &shared);
        },
        move |error| {
            // Route changes and underruns leave the stream usable.
            if !matches!(
                error.kind(),
                cpal::ErrorKind::DeviceChanged
                    | cpal::ErrorKind::Xrun
                    | cpal::ErrorKind::RealtimeDenied
            ) {
                errors.error.store(true, Ordering::Release);
            }
        },
        None,
    )
}
/// The callback must release consumption even when sample conversion unwinds.
struct CallbackGate<'a>(&'a AtomicU8);
impl<'a> CallbackGate<'a> {
    fn acquire(gate: &'a AtomicU8) -> Option<Self> {
        gate.compare_exchange(0, 1, Ordering::Acquire, Ordering::Relaxed)
            .ok()
            .map(|_| Self(gate))
    }
}
impl Drop for CallbackGate<'_> {
    fn drop(&mut self) {
        self.0.store(0, Ordering::Release);
    }
}

fn render<T: cpal::SizedSample + cpal::FromSample<f32>>(
    out: &mut [T],
    consumer: &mut rtrb::Consumer<Sample>,
    shared: &Shared,
) {
    // The unwind boundary stays inside CPAL's callback, before any backend
    // or FFI frame. The normal path only uses stack state and atomics.
    if catch_unwind(AssertUnwindSafe(|| render_buffer(out, consumer, shared))).is_err() {
        out.fill(T::EQUILIBRIUM);
        shared.playing.store(false, Ordering::Release);
        shared.error.store(true, Ordering::Release);
    }
}
fn render_buffer<T: cpal::SizedSample + cpal::FromSample<f32>>(
    out: &mut [T],
    consumer: &mut rtrb::Consumer<Sample>,
    shared: &Shared,
) {
    let Some(_gate) = CallbackGate::acquire(&shared.gate) else {
        out.fill(T::EQUILIBRIUM);
        return;
    };
    #[cfg(test)]
    assert!(
        !shared.panic_in_callback.swap(false, Ordering::AcqRel),
        "injected callback panic"
    );
    for value in out {
        let mut sample = 0.0;
        if shared.playing.load(Ordering::Acquire) {
            while let Ok(next) = consumer.pop() {
                if next.generation != shared.generation.load(Ordering::SeqCst)
                    || (next.serial > shared.skip_start.load(Ordering::Acquire)
                        && next.serial <= shared.skip_end.load(Ordering::Acquire))
                {
                    continue;
                }
                sample = next.value;
                shared.position.store(next.position, Ordering::Release);
                shared.consumed.store(next.serial, Ordering::Release);
                break;
            }
        } else {
            // Discard obsolete buffers even while paused, without consuming valid audio.
            while consumer
                .peek()
                .is_ok_and(|s| s.generation != shared.generation.load(Ordering::SeqCst))
            {
                let _ = consumer.pop();
            }
        }
        *value = T::from_sample(sample);
    }
}
struct Segment {
    start: u64,
    end: u64,
    cursor: (Option<usize>, usize, bool),
    events: Vec<PlayerEvent>,
}
fn emit(events: &PlayerEvents, mut event: PlayerEvent, generation: u64) {
    match &mut event {
        PlayerEvent::Started {
            generation: value, ..
        }
        | PlayerEvent::Failed {
            generation: value, ..
        }
        | PlayerEvent::Ended {
            generation: value, ..
        } => *value = generation,
        PlayerEvent::Command(_) | PlayerEvent::Window { .. } | PlayerEvent::Interrupted(_) => {}
    }
    let _ = events.send(event);
}

fn observe(
    segments: &mut VecDeque<Segment>,
    shared: &Shared,
    events: &PlayerEvents,
    channels: usize,
    audible: &mut (Option<usize>, usize, bool),
    generation: u64,
) -> u64 {
    let consumed = shared.consumed.load(Ordering::Acquire);
    for segment in segments.iter_mut() {
        if consumed > segment.start {
            for event in segment.events.drain(..) {
                emit(events, event, generation);
            }
            *audible = segment.cursor;
            audible.1 += ((consumed.min(segment.end) - segment.start) as usize) / channels;
            audible.2 = true;
        }
    }
    while segments.front().is_some_and(|s| consumed >= s.end) {
        segments.pop_front();
    }
    consumed
}

fn run<S>(
    receiver: mpsc::Receiver<Command>,
    output: Output<S>,
    shared: Arc<Shared>,
    events: PlayerEvents,
    mut reopen: impl FnMut() -> Result<Output<S>, String>,
) {
    let (stream, mut producer, mut rate, mut channels) = output;
    let mut stream = Some(stream);
    let mut engine = Engine::new(rate, channels);
    let mut segments = VecDeque::<Segment>::new();
    let mut audible = (None, 0, false);
    let mut serial = 0u64;
    let mut generation = 0;
    let mut event_generation = 0;
    let mut state = PlayerState::Stopped;
    let mut exhausted = false;
    let mut trailing = Vec::new();
    let mut buffer = vec![0.0; 256 * channels];
    loop {
        observe(
            &mut segments,
            &shared,
            &events,
            channels,
            &mut audible,
            event_generation,
        );
        if exhausted && segments.is_empty() && state == PlayerState::Playing {
            for event in trailing.drain(..) {
                emit(&events, event, event_generation);
            }
            state = PlayerState::Stopped;
            shared.playing.store(false, Ordering::Release);
        }
        if shared.error.swap(false, Ordering::AcqRel) {
            shared.playing.store(false, Ordering::Release);
            // Dropping the stream finishes any callback before the final
            // consumed cursor is read. Queued, unheard audio is discarded.
            drop(stream.take());
            observe(
                &mut segments,
                &shared,
                &events,
                channels,
                &mut audible,
                event_generation,
            );
            engine.restore(audible);
            segments.clear();
            trailing.clear();
            exhausted = false;
            generation = shared.generation.fetch_add(1, Ordering::SeqCst) + 1;
            shared.skip_start.store(0, Ordering::Release);
            shared.skip_end.store(0, Ordering::Release);
            eprintln!("audio output lost; Play will reopen the default device");
            let _ = events.send(PlayerEvent::Command(crate::Command::Pause));
            state = PlayerState::Paused;
        }
        // There is no callback to monitor while disconnected. Retry only
        // when Play arrives, and sleep on the command channel until then.
        let command = if stream.is_some() {
            receiver.try_recv()
        } else {
            receiver
                .recv()
                .map_err(|_| mpsc::TryRecvError::Disconnected)
        };
        match command {
            Ok(command) => {
                // The callback never waits. Claim its consumption gate before
                // checking a refill, so a boundary cannot move during application.
                while shared
                    .gate
                    .compare_exchange(0, 2, Ordering::Acquire, Ordering::Relaxed)
                    .is_err()
                {
                    thread::yield_now();
                }
                let consumed = observe(
                    &mut segments,
                    &shared,
                    &events,
                    channels,
                    &mut audible,
                    event_generation,
                );
                let mut flush = false;
                let mut keep = false;
                match command {
                    #[cfg(test)]
                    Command::EndWorker { panic } => {
                        assert!(!panic, "injected worker panic");
                        break;
                    }
                    Command::Window(window) => {
                        if window
                            .if_playing
                            .is_some_and(|id| engine.id_at(audible.0) != Some(id))
                        {
                            let _ = events.send(PlayerEvent::Window {
                                seq: window.seq,
                                applied: false,
                            });
                            shared.gate.store(0, Ordering::Release);
                            continue;
                        }
                        event_generation = window.generation;
                        trailing.clear();
                        let current = window.current;
                        engine.restore(audible);
                        let same = engine.id().is_some()
                            && engine.id() == window.items.get(current).map(|i| i.id);
                        if same {
                            // Keep already queued frames of the audible occurrence. Replace
                            // only the samples and decoders after that occurrence.
                            let mut end = consumed;
                            let mut resume = audible;
                            for segment in &segments {
                                if segment.cursor.0 != audible.0 {
                                    break;
                                }
                                end = segment.end;
                                resume = segment.cursor;
                                resume.1 += ((segment.end - segment.start) as usize) / channels;
                            }
                            shared.skip_start.store(end, Ordering::Release);
                            shared.skip_end.store(serial, Ordering::Release);
                            segments.retain(|s| s.end <= end);
                            engine.restore(resume);
                            engine.set_window(window);
                            for segment in &mut segments {
                                segment.cursor.0 = Some(current);
                            }
                            audible.0 = Some(current);
                            keep = true;
                        } else {
                            shared.playing.store(false, Ordering::Release);
                            engine.set_window(window);
                            audible = engine.cursor();
                            flush = true;
                        }
                        // Engine acknowledges application before decoding can
                        // produce any events for this window. Do not buffer it
                        // with audio: acknowledgements describe commands handled.
                        while let Some(event) = engine.pop_event() {
                            let _ = events.send(event);
                        }
                        exhausted = false;
                    }
                    Command::Seek(ms) => {
                        flush = true;
                        shared.playing.store(false, Ordering::Release);
                        engine.restore(audible);
                        engine.seek(ms);
                        audible = engine.cursor();
                        exhausted = false;
                    }
                    Command::Stop => {
                        flush = true;
                        engine = Engine::new(rate, channels);
                        audible = (None, 0, false);
                        state = PlayerState::Stopped;
                        exhausted = false;
                    }
                    Command::Play => {
                        if stream.is_none() {
                            match reopen() {
                                Ok((replacement, next_producer, next_rate, next_channels)) => {
                                    engine.reconfigure(next_rate, next_channels, audible);
                                    audible = engine.cursor();
                                    producer = next_producer;
                                    stream = Some(replacement);
                                    rate = next_rate;
                                    channels = next_channels;
                                    buffer.resize(256 * channels, 0.0);
                                    shared
                                        .position
                                        .store(engine.position_ms(), Ordering::Release);
                                }
                                Err(error) => {
                                    eprintln!("cannot reopen audio output: {error}");
                                    state = PlayerState::Paused;
                                    shared.playing.store(false, Ordering::Release);
                                    let _ =
                                        events.send(PlayerEvent::Command(crate::Command::Pause));
                                    shared.gate.store(0, Ordering::Release);
                                    continue;
                                }
                            }
                        }
                        if audible.0.is_some() && state != PlayerState::Playing {
                            state = PlayerState::Playing;
                        }
                    }
                    Command::Pause => {
                        if state == PlayerState::Playing {
                            state = PlayerState::Paused;
                        }
                    }
                }
                if flush {
                    trailing.clear();
                    generation = shared.generation.fetch_add(1, Ordering::SeqCst) + 1;
                    shared.skip_start.store(0, Ordering::Release);
                    shared.skip_end.store(0, Ordering::Release);
                    segments.clear();
                    shared
                        .position
                        .store(engine.position_ms(), Ordering::Release);
                }
                if !keep {
                    shared
                        .playing
                        .store(state == PlayerState::Playing, Ordering::Release);
                }
                shared.gate.store(0, Ordering::Release);
                continue;
            }
            Err(mpsc::TryRecvError::Disconnected) => break,
            Err(mpsc::TryRecvError::Empty) => {}
        }
        if stream.is_some() && !exhausted && audible.0.is_some() && producer.slots() >= buffer.len()
        {
            let count = engine.fill(&mut buffer);
            let cursor = engine.cursor();
            let mut pending = Vec::new();
            while let Some(event) = engine.pop_event() {
                pending.push(event);
            }
            if count == 0 {
                exhausted = true;
                // Failures after the last audible item belong at the end, too.
                trailing.extend(pending);
            } else {
                let start_frame = cursor.1 - count / channels;
                segments.push_back(Segment {
                    start: serial,
                    end: serial + count as u64,
                    cursor: (cursor.0, start_frame, cursor.2),
                    events: pending,
                });
                for (i, value) in buffer[..count].iter().enumerate() {
                    serial += 1;
                    let position =
                        ((start_frame + (i + 1) / channels) as u64 * 1000) / u64::from(rate);
                    let _ = producer.push(Sample {
                        value: *value,
                        generation,
                        serial,
                        position,
                    });
                }
            }
        } else {
            thread::sleep(Duration::from_millis(2));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Item;
    use std::{path::PathBuf, time::Instant};
    use tape_core::ops::{DeviceId, OpId, TrackId};

    fn item(id: u64) -> Item {
        Item {
            id,
            track: TrackId(OpId::new(DeviceId(1), 1)),
            path: PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("../import/tests/fixtures/sine.flac"),
            title: String::new(),
            artist: String::new(),
            album: None,
            cover: None,
            duration_ms: Some(1000),
        }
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
                || Err("no test device".into()),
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
                run(receiver, ((), producer, 48_000, 2), state, events, || {
                    Err("no test device".into())
                })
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
                move || {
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
            run(receiver, ((), producer, 48_000, 2), state, events, || {
                Err("no test device".into())
            })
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
}

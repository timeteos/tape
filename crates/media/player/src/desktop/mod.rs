//! Desktop output and a device-free decoding engine.
mod decode;
mod engine;
pub use engine::Engine;

use crate::{Player, PlayerEvent, PlayerEvents, PlayerState, Window};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use std::{
    collections::VecDeque,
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
}

/// A desktop player. Commands return before decoding or device work starts.
/// Dropping it closes the command channel; the worker then releases the stream.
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
                            run(receiver, producer, rate, channels, state, events);
                        }
                        drop(stream);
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

type Output = (cpal::Stream, rtrb::Producer<Sample>, u32, usize);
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
        move |_| {
            errors.error.store(true, Ordering::Release);
        },
        None,
    )
}
fn render<T: cpal::SizedSample + cpal::FromSample<f32>>(
    out: &mut [T],
    consumer: &mut rtrb::Consumer<Sample>,
    shared: &Shared,
) {
    if shared
        .gate
        .compare_exchange(0, 1, Ordering::Acquire, Ordering::Relaxed)
        .is_err()
    {
        out.fill(T::from_sample(0.0));
        return;
    }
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
    shared.gate.store(0, Ordering::Release);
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
        PlayerEvent::Command(_) => {}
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

fn run(
    receiver: mpsc::Receiver<Command>,
    mut producer: rtrb::Producer<Sample>,
    rate: u32,
    channels: usize,
    shared: Arc<Shared>,
    events: PlayerEvents,
) {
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
            let _ = events.send(PlayerEvent::Command(crate::Command::Pause));
            state = PlayerState::Paused;
            shared.playing.store(false, Ordering::Release);
        }
        match receiver.try_recv() {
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
                    Command::Window(window) => {
                        if window
                            .if_playing
                            .is_some_and(|id| engine.id_at(audible.0) != Some(id))
                        {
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
        if !exhausted && audible.0.is_some() && producer.slots() >= buffer.len() {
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
    fn restoring_a_queued_occurrence_reopens_its_decoder() {
        let mut engine = Engine::new(48_000, 2);
        engine.set_window(Window {
            generation: 1,
            items: vec![item(1), item(2)],
            current: 0,
            if_playing: None,
        });
        let mut track = vec![0.0; 96_000];
        assert_eq!(engine.fill(&mut track), track.len());
        engine.pop_event();
        assert_eq!(engine.fill(&mut [0.0; 512]), 512);
        assert_eq!(engine.id(), Some(2));
        // The producer moved on, but the sink still holds the end of item 1.
        // Replacing its upcoming items must resume after those queued frames.
        engine.restore((Some(0), 48_000 - 256, true));
        engine.set_window(Window {
            generation: 2,
            items: vec![item(1), item(3)],
            current: 0,
            if_playing: Some(1),
        });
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
        let worker = thread::spawn(move || run(receiver, producer, 48_000, 2, state, events));
        sender
            .send(Command::Window(Window {
                generation: 1,
                items: vec![item(1), item(2)],
                current: 0,
                if_playing: None,
            }))
            .unwrap();
        wait(|| consumer.slots() >= 512);
        assert!(
            received.try_recv().is_err(),
            "buffering must not report Started"
        );
        sender
            .send(Command::Window(Window {
                generation: 2,
                items: vec![item(1), item(2)],
                current: 0,
                if_playing: Some(1),
            }))
            .unwrap();
        sender.send(Command::Play).unwrap();
        wait(|| shared.playing.load(Ordering::Acquire));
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

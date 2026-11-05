use super::decode::Audio;
use crate::{Item, PlayerEvent, Window};
use std::{
    collections::VecDeque,
    panic::{AssertUnwindSafe, catch_unwind},
};

/// A decoder may panic on malformed input. Discard that item's decoder
/// after an unwind, just as for a normal decoding error.
fn try_decode<T>(operation: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
    match catch_unwind(AssertUnwindSafe(operation)) {
        Ok(result) => result,
        Err(payload) => {
            let message = payload
                .downcast_ref::<String>()
                .map(String::as_str)
                .or_else(|| payload.downcast_ref::<&str>().copied())
                .unwrap_or("unknown panic");
            Err(format!("audio decoder panicked: {message}"))
        }
    }
}

struct Ready {
    item: Item,
    audio: Option<Result<Audio, String>>,
    /// The next frame to hand out from this decoder.
    frame: usize,
}

/// Device-free window decoder. `fill` hands out whole interleaved frames.
/// Events describe the audio handed out, so a buffered sink must delay them
/// until it consumes that audio.
pub struct Engine {
    generation: u64,
    rate: u32,
    channels: usize,
    items: Vec<Ready>,
    current: Option<usize>,
    frame: usize,
    started: bool,
    ended: bool,
    events: VecDeque<PlayerEvent>,
}
impl Engine {
    pub fn new(rate: u32, channels: usize) -> Self {
        assert!(rate > 0 && channels > 0);
        Self {
            generation: 0,
            rate,
            channels,
            items: Vec::new(),
            current: None,
            frame: 0,
            started: false,
            ended: false,
            events: VecDeque::new(),
        }
    }
    pub fn set_window(&mut self, window: Window) {
        if window.if_playing.is_some_and(|id| self.id() != Some(id)) {
            self.events.push_back(PlayerEvent::Window {
                seq: window.seq,
                applied: false,
            });
            return;
        }
        let Window {
            items,
            current,
            generation,
            seq,
            ..
        } = window;
        let same = self.id().is_some() && self.id() == items.get(current).map(|item| item.id);
        self.generation = generation;
        let mut old = std::mem::take(&mut self.items);
        self.items = items
            .into_iter()
            .enumerate()
            .map(|(index, item)| {
                let previous = old.iter_mut().find(|ready| ready.item.id == item.id);
                // Only the current decoder and the first block of the next entry
                // stay ready. A previous entry starts over when selected again.
                let (audio, frame) = match previous {
                    Some(ready)
                        if index == current || (index == current + 1 && ready.frame == 0) =>
                    {
                        (ready.audio.take(), ready.frame)
                    }
                    _ => (None, 0),
                };
                Ready { item, audio, frame }
            })
            .collect();
        self.current = (current < self.items.len()).then_some(current);
        if !same {
            self.frame = 0;
            self.started = false;
            self.ended = false;
        }
        // Window acknowledgements survive audio replacement and flushing.
        self.events
            .retain(|event| matches!(event, PlayerEvent::Window { .. }));
        self.events
            .push_back(PlayerEvent::Window { seq, applied: true });
    }
    fn prepare(&mut self, index: usize) {
        if self.items[index].audio.is_none() {
            self.items[index].audio = Some(try_decode(|| {
                Audio::open(&self.items[index].item, self.rate, self.channels)
            }));
            self.items[index].frame = 0;
        }
    }
    fn align(&mut self, index: usize, frame: usize) {
        self.prepare(index);
        if self.items[index].frame != frame {
            let ready = &mut self.items[index];
            if let Some(Ok(audio)) = &mut ready.audio {
                match try_decode(|| audio.seek(frame)) {
                    Ok(reached) => ready.frame = reached,
                    Err(reason) => ready.audio = Some(Err(reason)),
                }
            }
        }
    }
    /// Returns samples written. Zero means the window ended or is empty.
    /// A call stops at an item boundary, which lets sinks record that boundary.
    pub fn fill(&mut self, out: &mut [f32]) -> usize {
        let capacity = out.len() / self.channels * self.channels;
        if capacity == 0 || self.ended {
            return 0;
        }
        while let Some(index) = self.current {
            self.align(index, self.frame);
            self.frame = self.items[index].frame;
            if let Some(Err(reason)) = &self.items[index].audio {
                self.events.push_back(PlayerEvent::Failed {
                    id: self.items[index].item.id,
                    generation: self.generation,
                    reason: reason.clone(),
                });
                if !self.next() {
                    return 0;
                }
                continue;
            }
            if index + 1 < self.items.len() {
                self.prepare(index + 1);
            }
            let mut count = 0;
            let mut failure = None;
            if let Some(Ok(audio)) = &mut self.items[index].audio {
                while count < capacity {
                    if let Err(reason) = try_decode(|| audio.refill()) {
                        failure = Some(reason);
                        break;
                    }
                    if audio.samples.is_empty() {
                        break;
                    }
                    let available = (capacity - count).min(audio.samples.len());
                    for value in &mut out[count..count + available] {
                        *value = audio.samples.pop_front().expect("available sample");
                    }
                    count += available;
                }
            }
            if let Some(reason) = failure {
                self.items[index].audio = Some(Err(reason));
            }
            if count == 0 {
                if matches!(self.items[index].audio, Some(Err(_))) {
                    continue;
                }
                if !self.next() {
                    return 0;
                }
                continue;
            }
            if !self.started {
                self.events.push_back(PlayerEvent::Started {
                    id: self.items[index].item.id,
                    generation: self.generation,
                });
                self.started = true;
            }
            self.frame += count / self.channels;
            self.items[index].frame = self.frame;
            return count;
        }
        0
    }
    fn next(&mut self) -> bool {
        if let Some(i) = self.current.filter(|i| i + 1 < self.items.len()) {
            self.items[i].audio = None;
            self.items[i].frame = 0;
            self.current = Some(i + 1);
            self.frame = 0;
            self.started = false;
            true
        } else {
            self.ended = true;
            if let Some(i) = self.current {
                self.events.push_back(PlayerEvent::Ended {
                    id: self.items[i].item.id,
                    generation: self.generation,
                });
            }
            false
        }
    }
    pub fn position_ms(&self) -> u64 {
        self.frame as u64 * 1000 / u64::from(self.rate)
    }
    pub fn seek(&mut self, ms: u64) {
        if let Some(i) = self.current {
            self.prepare(i);
            let target =
                (u128::from(ms) * u128::from(self.rate) / 1000).min(usize::MAX as u128) as usize;
            if let Some(Ok(audio)) = &mut self.items[i].audio {
                match try_decode(|| audio.seek(target)) {
                    Ok(reached) => {
                        self.frame = reached;
                        self.items[i].frame = reached;
                    }
                    Err(reason) => self.items[i].audio = Some(Err(reason)),
                }
            }
            self.ended = false;
        }
    }
    /// Counts queued source and output samples plus one resampling block.
    /// Handed-out samples are not retained. Codec and FFT workspaces are fixed
    /// per entry and are not included.
    #[doc(hidden)]
    pub fn buffered_samples(&self) -> usize {
        self.items
            .iter()
            .filter_map(|ready| ready.audio.as_ref()?.as_ref().ok())
            .map(Audio::buffered_samples)
            .sum()
    }
    pub fn pop_event(&mut self) -> Option<PlayerEvent> {
        self.events.pop_front()
    }
    pub(super) fn id_at(&self, index: Option<usize>) -> Option<u64> {
        index.and_then(|i| self.items.get(i)).map(|r| r.item.id)
    }
    pub(super) fn id(&self) -> Option<u64> {
        self.id_at(self.current)
    }
    pub(super) fn cursor(&self) -> (Option<usize>, usize, bool) {
        (self.current, self.frame, self.started)
    }
    /// Rebuilds decoding for a replacement output without repeating Started.
    pub(super) fn reconfigure(
        &mut self,
        rate: u32,
        channels: usize,
        mut cursor: (Option<usize>, usize, bool),
    ) {
        cursor.1 = (cursor.1 as u128 * u128::from(rate) / u128::from(self.rate)) as usize;
        self.rate = rate;
        self.channels = channels;
        for ready in &mut self.items {
            ready.audio = None;
            ready.frame = 0;
        }
        self.restore(cursor);
    }
    pub(super) fn restore(&mut self, cursor: (Option<usize>, usize, bool)) {
        // Reposition lazily. Keeping a queued current occurrence never needs
        // a seek when its last queued frame matches the decoder's position.
        self.current = cursor.0;
        self.frame = cursor.1;
        self.started = cursor.2;
        self.ended = false;
        // Window acknowledgements survive audio replacement and flushing.
        self.events
            .retain(|event| matches!(event, PlayerEvent::Window { .. }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use tape_core::ops::{DeviceId, OpId, TrackId};

    #[test]
    fn decoder_panics_fail_only_the_current_item() {
        for during_seek in [false, true] {
            let item = Item {
                id: 1,
                track: TrackId(OpId::new(DeviceId(1), 1)),
                path: PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                    .join("../import/tests/fixtures/sine.flac"),
                title: String::new(),
                artist: String::new(),
                album: None,
                cover: None,
                duration_ms: Some(1000),
            };
            let mut engine = Engine::new(48_000, 2);
            engine.set_window(Window {
                seq: 1,
                generation: 7,
                items: vec![item.clone(), Item { id: 2, ..item }],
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
            engine.prepare(0);
            engine.items[0]
                .audio
                .as_mut()
                .unwrap()
                .as_mut()
                .unwrap()
                .panic_on_decode = true;
            if during_seek {
                engine.seek(500);
            }
            assert_eq!(engine.fill(&mut [0.0; 512]), 512);
            assert!(
                matches!(engine.pop_event(), Some(PlayerEvent::Failed { id: 1, generation: 7, reason }) if reason.contains("injected decoder panic"))
            );
            assert_eq!(
                engine.pop_event(),
                Some(PlayerEvent::Started {
                    id: 2,
                    generation: 7
                })
            );
            assert!(engine.pop_event().is_none());
            assert_eq!(engine.id(), Some(2));
            assert!(engine.fill(&mut [0.0; 512]) > 0);
        }
    }
}

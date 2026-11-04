//! A simulated player, for tests.
//!
//! Deterministic, in a virtual time the test drives with
//! [`SimHandle::advance`]: no timers, no threads. Items "play" for their
//! `duration_ms` (1000 if unknown). An item whose file name starts with
//! `broken` fails when it would start.

use std::sync::{Arc, Mutex, MutexGuard};

use tape_core::ops::TrackId;

use crate::{Command, Item, Player, PlayerEvent, PlayerEvents, PlayerState};

const DEFAULT_DURATION_MS: u64 = 1000;

struct State {
    events: PlayerEvents,
    items: Vec<Item>,
    /// Index in `items`. After the last item ends it stays there, stopped.
    current: Option<usize>,
    position_ms: u64,
    state: PlayerState,
    /// The number of the latest window, put in the events.
    window: u64,
    windows: Vec<(Vec<TrackId>, usize)>,
    given: Vec<Item>,
}

impl State {
    fn send(&self, event: PlayerEvent) {
        // The receiver may be gone at the end of a test.
        let _ = self.events.send(event);
    }

    fn duration(&self, index: usize) -> u64 {
        self.items[index].duration_ms.unwrap_or(DEFAULT_DURATION_MS)
    }

    fn set_state(&mut self, state: PlayerState) {
        if self.state != state {
            self.state = state;
            self.send(PlayerEvent::State(state));
        }
    }

    fn is_broken(&self, index: usize) -> bool {
        self.items[index]
            .path
            .file_name()
            .is_some_and(|name| name.to_string_lossy().starts_with("broken"))
    }

    /// Starts `index` from its beginning; a broken one fails and the next
    /// starts. Returns false if the window ran out.
    fn start_item(&mut self, mut index: usize) -> bool {
        loop {
            self.current = Some(index);
            self.position_ms = 0;
            if !self.is_broken(index) {
                let track = self.items[index].track;
                let window = self.window;
                self.send(PlayerEvent::Started { track, window });
                return true;
            }
            let track = self.items[index].track;
            self.send(PlayerEvent::Failed {
                track,
                reason: "simulated: broken file".to_string(),
                window: self.window,
            });
            if index + 1 >= self.items.len() {
                self.position_ms = 0;
                self.set_state(PlayerState::Stopped);
                return false;
            }
            index += 1;
        }
    }

    fn advance(&mut self, mut ms: u64) {
        while self.state == PlayerState::Playing {
            let Some(index) = self.current else { return };
            let left = self.duration(index).saturating_sub(self.position_ms);
            if ms < left {
                self.position_ms += ms;
                return;
            }
            ms -= left;
            if index + 1 < self.items.len() {
                self.start_item(index + 1);
            } else {
                self.position_ms = self.duration(index);
                self.set_state(PlayerState::Stopped);
            }
        }
    }
}

/// The simulated [`Player`].
pub struct SimPlayer {
    state: Arc<Mutex<State>>,
}

/// The test's hand on a [`SimPlayer`]: moves its time, presses the
/// system's buttons, reads what it was told.
#[derive(Clone)]
pub struct SimHandle {
    state: Arc<Mutex<State>>,
}

impl SimPlayer {
    pub fn new(events: PlayerEvents) -> (SimPlayer, SimHandle) {
        let state = Arc::new(Mutex::new(State {
            events,
            items: Vec::new(),
            current: None,
            position_ms: 0,
            state: PlayerState::Stopped,
            window: 0,
            windows: Vec::new(),
            given: Vec::new(),
        }));
        (
            SimPlayer {
                state: state.clone(),
            },
            SimHandle { state },
        )
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().expect("sim state")
    }
}

impl Player for SimPlayer {
    fn set_window(&mut self, items: Vec<Item>, current: usize, window: u64) {
        let mut sim = self.lock();
        sim.window = window;
        sim.windows
            .push((items.iter().map(|item| item.track).collect(), current));
        sim.given.extend(items.iter().cloned());
        let playing = sim.current.map(|index| sim.items[index].track);
        let same = playing.is_some() && playing == items.get(current).map(|item| item.track);
        sim.items = items;
        if sim.items.is_empty() {
            sim.current = None;
        } else if same {
            sim.current = Some(current);
        } else {
            sim.start_item(current);
        }
    }

    fn play(&mut self) {
        let mut sim = self.lock();
        if sim.current.is_some() {
            sim.set_state(PlayerState::Playing);
        }
    }

    fn pause(&mut self) {
        let mut sim = self.lock();
        if sim.state == PlayerState::Playing {
            sim.set_state(PlayerState::Paused);
        }
    }

    fn seek(&mut self, position_ms: u64) {
        let mut sim = self.lock();
        if let Some(index) = sim.current {
            sim.position_ms = position_ms.min(sim.duration(index));
        }
    }

    fn stop(&mut self) {
        let mut sim = self.lock();
        sim.items.clear();
        sim.current = None;
        sim.position_ms = 0;
        sim.state = PlayerState::Stopped;
        sim.send(PlayerEvent::State(PlayerState::Stopped));
    }

    fn position_ms(&self) -> u64 {
        self.lock().position_ms
    }
}

impl SimHandle {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().expect("sim state")
    }

    /// Lets `ms` of time pass. If playing, the window plays through: each
    /// item that ends is followed by the next (a `Started` event), and when
    /// the window runs out the state is `Stopped`.
    pub fn advance(&self, ms: u64) {
        self.lock().advance(ms);
    }

    /// Presses a button of the system's controls.
    pub fn press(&self, command: Command) {
        self.lock().send(PlayerEvent::Command(command));
    }

    /// Every `set_window` call: the tracks, and the index of the current.
    pub fn windows(&self) -> Vec<(Vec<TrackId>, usize)> {
        self.lock().windows.clone()
    }

    /// Every item ever given to `set_window`.
    pub fn items_given(&self) -> Vec<Item> {
        self.lock().given.clone()
    }

    /// The number of the latest window given.
    pub fn window_number(&self) -> u64 {
        self.lock().window
    }

    pub fn current(&self) -> Option<TrackId> {
        let sim = self.lock();
        sim.current.map(|index| sim.items[index].track)
    }

    pub fn state(&self) -> PlayerState {
        self.lock().state
    }

    pub fn position_ms(&self) -> u64 {
        self.lock().position_ms
    }
}

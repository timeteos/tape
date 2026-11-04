//! A simulated player, for tests.
//!
//! Deterministic, in a virtual time the test drives with
//! [`SimHandle::advance`]: no timers, no threads. Items "play" for their
//! `duration_ms` (1000 if unknown). An item whose file name starts with
//! `broken` fails when it would start. An item is announced (`Started`,
//! `Failed`) when it is heard: when it is selected while playing, or when
//! `play` is called on it. Windows are applied at once, with the
//! `if_playing` check, as a real player does on its own thread; or, after
//! [`SimHandle::queue_windows`], when the test says
//! ([`SimHandle::apply_windows`]), as an asynchronous player does.

use std::sync::{Arc, Mutex, MutexGuard};

use tape_core::ops::TrackId;

use crate::{Command, Item, Player, PlayerEvent, PlayerEvents, PlayerState, Window};

const DEFAULT_DURATION_MS: u64 = 1000;

struct State {
    events: PlayerEvents,
    items: Vec<Item>,
    /// Index in `items`. After the last item ends it stays there, stopped.
    current: Option<usize>,
    position_ms: u64,
    state: PlayerState,
    /// The windows applied: the tracks, and the index of the current.
    windows: Vec<(Vec<TrackId>, usize)>,
    dropped: usize,
    /// The selected item has not been announced yet (not heard).
    unannounced: bool,
    /// Windows wait for `apply_windows`.
    queueing: bool,
    queued: Vec<Window>,
    /// The generation of the last window applied, put in the events.
    generation: u64,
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

    fn is_broken(&self, index: usize) -> bool {
        self.items[index]
            .path
            .file_name()
            .is_some_and(|name| name.to_string_lossy().starts_with("broken"))
    }

    fn ended(&mut self, index: usize) {
        self.position_ms = self.duration(index);
        self.state = PlayerState::Stopped;
        let id = self.items[index].id;
        let generation = self.generation;
        self.send(PlayerEvent::Ended { id, generation });
    }

    /// Selects `index`, from its beginning. It is announced when heard.
    fn select(&mut self, index: usize) {
        self.current = Some(index);
        self.position_ms = 0;
        self.unannounced = true;
        if self.state == PlayerState::Playing {
            self.announce();
        }
    }

    /// The selected item is heard: it starts; a broken one fails and the
    /// next starts, or the window ends.
    fn announce(&mut self) {
        self.unannounced = false;
        while let Some(index) = self.current {
            let id = self.items[index].id;
            let generation = self.generation;
            if !self.is_broken(index) {
                self.send(PlayerEvent::Started { id, generation });
                return;
            }
            self.send(PlayerEvent::Failed {
                id,
                reason: "simulated: broken file".to_string(),
                generation,
            });
            if index + 1 >= self.items.len() {
                self.ended(index);
                return;
            }
            self.current = Some(index + 1);
            self.position_ms = 0;
        }
    }

    /// Applies a window, unless it is a refill of an item no longer
    /// playing.
    fn apply(&mut self, window: Window) {
        let playing = self.current.map(|index| self.items[index].id);
        if let Some(id) = window.if_playing
            && playing != Some(id)
        {
            self.dropped += 1;
            return;
        }
        let Window {
            items,
            current,
            generation,
            ..
        } = window;
        self.generation = generation;
        self.windows
            .push((items.iter().map(|item| item.track).collect(), current));
        self.given.extend(items.iter().cloned());
        let same = playing.is_some() && playing == items.get(current).map(|item| item.id);
        self.items = items;
        if self.items.is_empty() {
            self.current = None;
        } else if same {
            self.current = Some(current);
        } else {
            self.select(current);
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
                self.select(index + 1);
            } else {
                self.ended(index);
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
            windows: Vec::new(),
            dropped: 0,
            unannounced: false,
            queueing: false,
            queued: Vec::new(),
            generation: 0,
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
    fn set_window(&mut self, window: Window) {
        let mut sim = self.lock();
        if sim.queueing {
            sim.queued.push(window);
        } else {
            sim.apply(window);
        }
    }

    fn play(&mut self) {
        let mut sim = self.lock();
        // A queueing player has the intent to play before it has a window.
        if sim.current.is_some() || sim.queueing {
            sim.state = PlayerState::Playing;
        }
        if sim.current.is_some() && sim.unannounced {
            sim.announce();
        }
    }

    fn pause(&mut self) {
        let mut sim = self.lock();
        if sim.state == PlayerState::Playing {
            sim.state = PlayerState::Paused;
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
        sim.unannounced = false;
        sim.queued.clear();
        sim.state = PlayerState::Stopped;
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
    /// the window runs out the player stops on its last item (`Ended`).
    pub fn advance(&self, ms: u64) {
        self.lock().advance(ms);
    }

    /// From now on windows wait for [`SimHandle::apply_windows`].
    pub fn queue_windows(&self, queueing: bool) {
        self.lock().queueing = queueing;
    }

    /// Applies the windows that waited, in order, each with its own check.
    pub fn apply_windows(&self) {
        let mut sim = self.lock();
        let queued = std::mem::take(&mut sim.queued);
        for window in queued {
            sim.apply(window);
        }
        if sim.state == PlayerState::Playing && sim.unannounced {
            sim.announce();
        }
    }

    /// Presses a button of the system's controls.
    pub fn press(&self, command: Command) {
        self.lock().send(PlayerEvent::Command(command));
    }

    /// Every window applied: the tracks, and the index of the current.
    pub fn windows(&self) -> Vec<(Vec<TrackId>, usize)> {
        self.lock().windows.clone()
    }

    /// How many refills were dropped, the player having moved on.
    pub fn dropped_windows(&self) -> usize {
        self.lock().dropped
    }

    /// Every item ever given in an applied window.
    pub fn items_given(&self) -> Vec<Item> {
        self.lock().given.clone()
    }

    pub fn current(&self) -> Option<TrackId> {
        let sim = self.lock();
        sim.current.map(|index| sim.items[index].track)
    }

    /// The id of the item playing (or stopped on).
    pub fn current_id(&self) -> Option<u64> {
        let sim = self.lock();
        sim.current.map(|index| sim.items[index].id)
    }

    pub fn state(&self) -> PlayerState {
        self.lock().state
    }

    pub fn position_ms(&self) -> u64 {
        self.lock().position_ms
    }
}

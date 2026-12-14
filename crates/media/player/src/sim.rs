//! A simulated player, for tests.
//!
//! Deterministic, in a virtual time the test drives with
//! [`SimHandle::advance`]: no timers, no threads. Items "play" for their
//! `duration_ms` (1000 if unknown). An item whose file name starts with
//! `broken` fails when it would start. An item is announced (`Started`,
//! `Failed`) when it is heard: when it is selected while playing, or when
//! `play` is called on it. Windows are applied at once, with the
//! `if_playing` check, as a real player does on its own thread; or, after
//! [`SimHandle::queue_commands`], in order when the test says
//! ([`SimHandle::apply_queued`]), as an asynchronous player does. Each
//! window is acknowledged with a `Window` event.

use std::sync::{Arc, Mutex, MutexGuard};

use tape_core::ops::TrackId;

use crate::{
    Command, Item, NewPlayer, Player, PlayerEvent, PlayerEvents, PlayerFactory, PlayerState, Window,
};

const DEFAULT_DURATION_MS: u64 = 1000;

/// What the player is told.
enum Op {
    Window(Window),
    Play,
    Pause,
    Seek(u64),
    Stop,
}

struct State {
    /// `None` after `close_events`: the player is dead.
    events: Option<PlayerEvents>,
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
    /// What the player is told waits for `apply_queued`, in order.
    queueing: bool,
    queued: Vec<Op>,
    /// The generation of the last window applied, put in the events.
    generation: u64,
    interrupted: bool,
    given: Vec<Item>,
}

impl State {
    fn send(&self, event: PlayerEvent) {
        // The receiver may be gone at the end of a test.
        if let Some(events) = &self.events {
            let _ = events.send(event);
        }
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
        if self.state == PlayerState::Playing && !self.interrupted {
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

    /// Does what the player is told now, or in its turn.
    fn tell(&mut self, op: Op) {
        if self.queueing {
            self.queued.push(op);
        } else {
            self.run(op);
        }
    }

    fn run(&mut self, op: Op) {
        match op {
            Op::Window(window) => self.apply(window),
            Op::Play => {
                if self.current.is_some() {
                    self.state = PlayerState::Playing;
                    if self.unannounced && !self.interrupted {
                        self.announce();
                    }
                }
            }
            Op::Pause => {
                if self.state == PlayerState::Playing {
                    self.state = PlayerState::Paused;
                }
            }
            Op::Seek(position_ms) => {
                if let Some(index) = self.current {
                    self.position_ms = position_ms.min(self.duration(index));
                }
            }
            Op::Stop => {
                if self.interrupted {
                    self.interrupted = false;
                    self.send(PlayerEvent::Interrupted(false));
                }
                self.items.clear();
                self.current = None;
                self.position_ms = 0;
                self.unannounced = false;
                self.state = PlayerState::Stopped;
            }
        }
    }

    /// Applies a window, unless it is a refill of an item no longer
    /// playing.
    fn apply(&mut self, window: Window) {
        let playing = self.current.map(|index| self.items[index].id);
        let seq = window.seq;
        if let Some(id) = window.if_playing
            && playing != Some(id)
        {
            self.dropped += 1;
            self.send(PlayerEvent::Window {
                seq,
                applied: false,
            });
            return;
        }
        self.send(PlayerEvent::Window { seq, applied: true });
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
        while self.state == PlayerState::Playing && !self.interrupted {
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

/// Makes [`SimPlayer`]s: nothing is heard. The default of the app's
/// services, and what its tests play with when they need no handle.
pub struct SimPlayerFactory;

impl PlayerFactory for SimPlayerFactory {
    fn create(&self) -> Result<NewPlayer, String> {
        let (events, receiver) = tokio::sync::mpsc::unbounded_channel();
        let (player, _handle) = SimPlayer::new(events);
        Ok((Box::new(player), receiver))
    }
}

impl SimPlayer {
    pub fn new(events: PlayerEvents) -> (SimPlayer, SimHandle) {
        let state = Arc::new(Mutex::new(State {
            events: Some(events),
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
            interrupted: false,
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
        self.lock().tell(Op::Window(window));
    }

    fn play(&mut self) {
        self.lock().tell(Op::Play);
    }

    fn pause(&mut self) {
        self.lock().tell(Op::Pause);
    }

    fn seek(&mut self, position_ms: u64) {
        self.lock().tell(Op::Seek(position_ms));
    }

    fn stop(&mut self) {
        self.lock().tell(Op::Stop);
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

    /// From now on what the player is told waits for
    /// [`SimHandle::apply_queued`], as for an asynchronous player.
    /// Turning it off first does what waited, in order.
    pub fn queue_commands(&self, queueing: bool) {
        let mut sim = self.lock();
        if !queueing {
            let queued = std::mem::take(&mut sim.queued);
            for op in queued {
                sim.run(op);
            }
        }
        sim.queueing = queueing;
    }

    /// The player dies: it says nothing more, and the channel closes.
    pub fn close_events(&self) {
        self.lock().events = None;
    }

    /// Does what waited (windows, play, pause, seek, stop), in the order
    /// it was told; each window with its own check.
    pub fn apply_queued(&self) {
        let mut sim = self.lock();
        let queued = std::mem::take(&mut sim.queued);
        for op in queued {
            sim.run(op);
        }
    }

    /// Temporarily silences playback without changing the user's intent.
    pub fn set_interrupted(&self, interrupted: bool) {
        let mut state = self.lock();
        if state.interrupted == interrupted {
            return;
        }
        state.interrupted = interrupted;
        state.send(PlayerEvent::Interrupted(interrupted));
        if !interrupted && state.state == PlayerState::Playing && state.unannounced {
            state.announce();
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

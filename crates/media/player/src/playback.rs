//! `Playback`: the tracklist and the commands, driving the platform's
//! player (ADR 0007, sections 2 to 4).
//!
//! The player is given a window of a few items and moves through it by
//! itself. The tracklist follows what is heard: when the player reports an
//! entry started, the tracklist is put on its track, whatever the app did
//! to the tracklist meanwhile (what the user inserted stays ahead).
//!
//! Every entry of a window has an id and a kind, fixed when it is made.
//! A window that refills (the player is on item `p`) is applied by the
//! player only if it still plays `p`; one that moves is applied always and
//! starts a new generation, so what the player said before it is ignored.
//! `Playback` never calls a player or `Tracks` from inside them: its lock
//! is held.

use std::collections::{HashSet, VecDeque};
use std::sync::{Arc, Weak};

use tape_core::ops::TrackId;
use tokio::sync::{Mutex, broadcast, mpsc, watch};

use crate::{Command, Item, Player, PlayerEvent, PlayerState, Repeat, Tracklist, Tracks, Window};

/// How many tracks after the current one the player is given.
const NEXT: usize = 2;
/// "Previous" restarts the current track if it has played more than this.
const RESTART_AFTER_MS: u64 = 3000;
/// How far ahead to look for a track the player went to, if an edit moved
/// it.
const SEARCH: usize = 16;
/// How many windows of one generation are remembered at most.
const WINDOWS_MAX: usize = 8;

/// What `Playback` publishes on every change.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct PlaybackState {
    pub status: PlayerState,
    pub current: Option<TrackId>,
    /// The tracklist's version: the UI reads the part it shows when it
    /// changes.
    pub version: u64,
    pub shuffled: bool,
    pub repeat: Repeat,
}

/// What happened, for the app: to record listens, to show problems.
#[derive(Debug, Clone, PartialEq)]
pub enum PlaybackEvent {
    /// `track` is now playing (and is the tracklist's current track).
    Started(TrackId),
    /// The file of `track` is not here: it was forgotten from the tracklist.
    Missing(TrackId),
    /// The player could not play `track` and went on.
    Failed { track: TrackId, reason: String },
}

/// How the ids of a window are chosen, and how the player takes it.
#[derive(Clone, Copy, PartialEq)]
enum Mode {
    /// An explicit move to a new current track: all ids are fresh.
    Fresh,
    /// An explicit move to the next entry, which the player may have ready.
    Forward,
    /// An explicit move to the previous entry.
    Back,
    /// The player plays the entry `playing`: the window is refilled around
    /// it, and dropped by the player if it has moved on.
    Refill,
}

/// What an entry was when it was made.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Kind {
    Previous,
    Current,
    Ahead,
    /// A copy of the current track under `Repeat::One`.
    RepeatCopy,
}

#[derive(Clone)]
struct Entry {
    id: u64,
    track: TrackId,
    kind: Kind,
}

struct Core {
    tracklist: Tracklist<TrackId>,
    player: Box<dyn Player>,
    /// What the app asked for (and the end of the tracklist): the player
    /// tells nothing of it.
    status: PlayerState,
    next_id: u64,
    /// The entry we believe the player plays.
    playing: Option<u64>,
    /// The windows sent in this generation, oldest first (those the player
    /// dropped included: it may have gone on into them). Those that do not
    /// hold the entry the player now plays are forgotten.
    windows: VecDeque<Vec<Entry>>,
    /// The number of the last explicit move. Events of an older one are
    /// from before it.
    generation: u64,
    /// Failures since the last start.
    fails: usize,
}

impl Core {
    /// The entry `id`, as the newest window holding it has it.
    fn find(&self, id: u64) -> Option<Entry> {
        self.windows
            .iter()
            .rev()
            .find_map(|window| window.iter().find(|entry| entry.id == id))
            .cloned()
    }

    /// The player is on `id`: the windows without it are older than the one
    /// it plays from.
    fn prune(&mut self, id: u64) {
        self.windows
            .retain(|window| window.iter().any(|entry| entry.id == id));
    }

    /// How many consecutive failures mean that nothing plays.
    fn budget(&self) -> usize {
        if self.tracklist.repeat() == Repeat::One {
            1
        } else {
            (self.tracklist.len() + self.tracklist.added().len()).max(1)
        }
    }
}

struct Inner {
    core: Mutex<Core>,
    state: watch::Sender<PlaybackState>,
    events: broadcast::Sender<PlaybackEvent>,
    tracks: Arc<dyn Tracks>,
}

/// The common part of playing: cheap to clone.
#[derive(Clone)]
pub struct Playback {
    inner: Arc<Inner>,
}

impl Playback {
    /// Starts following `events`, the receiver of the channel the player
    /// was given. Must be called within a tokio runtime. The following
    /// ends when the channel closes.
    pub fn start(
        player: Box<dyn Player>,
        events: mpsc::UnboundedReceiver<PlayerEvent>,
        tracks: Arc<dyn Tracks>,
    ) -> Self {
        let inner = Arc::new(Inner {
            core: Mutex::new(Core {
                tracklist: Tracklist::new(),
                player,
                status: PlayerState::Stopped,
                next_id: 1,
                playing: None,
                windows: VecDeque::new(),
                generation: 0,
                fails: 0,
            }),
            state: watch::channel(PlaybackState::default()).0,
            events: broadcast::channel(64).0,
            tracks,
        });
        tokio::spawn(follow(Arc::downgrade(&inner), events));
        Playback { inner }
    }

    pub async fn command(&self, command: Command) {
        let mut core = self.inner.core.lock().await;
        self.inner.run(&mut core, command).await;
        self.inner.publish(&core);
    }

    /// The state, published on every change.
    pub fn state(&self) -> watch::Receiver<PlaybackState> {
        self.inner.state.subscribe()
    }

    /// What happened, for the app.
    pub fn events(&self) -> broadcast::Receiver<PlaybackEvent> {
        self.inner.events.subscribe()
    }

    /// Reads the tracklist (for the UI: entries, added, upcoming...).
    pub async fn tracklist<R>(&self, read: impl FnOnce(&Tracklist<TrackId>) -> R) -> R {
        read(&self.inner.core.lock().await.tracklist)
    }

    /// The position in the current track, read from the player when it is
    /// shown: nothing polls.
    pub async fn position_ms(&self) -> u64 {
        self.inner.core.lock().await.player.position_ms()
    }

    /// How many entry ids are remembered (tests: it stays small).
    #[doc(hidden)]
    pub async fn known_len(&self) -> usize {
        let core = self.inner.core.lock().await;
        core.windows
            .iter()
            .flatten()
            .map(|entry| entry.id)
            .collect::<HashSet<_>>()
            .len()
    }
}

/// Reads the player's events until the channel closes or `Playback` is
/// gone. The events waiting are handled one by one, and the window is
/// refilled once for all of them: if the app was away while tracks played,
/// it catches up and the player is not sent back to a track it left.
async fn follow(inner: Weak<Inner>, mut events: mpsc::UnboundedReceiver<PlayerEvent>) {
    while let Some(event) = events.recv().await {
        let Some(inner) = inner.upgrade() else { return };
        let mut core = inner.core.lock().await;
        let mut moved = inner.on_event(&mut core, event).await;
        while let Ok(event) = events.try_recv() {
            moved |= inner.on_event(&mut core, event).await;
        }
        if moved && core.playing.is_some() {
            inner.window(&mut core, Mode::Refill).await;
        }
        inner.publish(&core);
    }
}

impl Inner {
    fn publish(&self, core: &Core) {
        let new = PlaybackState {
            status: core.status,
            current: core.tracklist.current(),
            version: core.tracklist.version(),
            shuffled: core.tracklist.shuffled(),
            repeat: core.tracklist.repeat(),
        };
        self.state.send_if_modified(|state| {
            let changed = *state != new;
            if changed {
                *state = new;
            }
            changed
        });
    }

    fn emit(&self, event: PlaybackEvent) {
        // Nobody may be listening.
        let _ = self.events.send(event);
    }

    /// True if the tracklist followed the player: the window must be
    /// refilled.
    async fn on_event(&self, core: &mut Core, event: PlayerEvent) -> bool {
        match event {
            PlayerEvent::Started { id, generation } if generation == core.generation => {
                self.on_started(core, id)
            }
            PlayerEvent::Failed {
                id,
                reason,
                generation,
            } if generation == core.generation => self.on_failed(core, id, reason),
            PlayerEvent::Ended { id, generation } if generation == core.generation => {
                self.on_ended(core, id).await;
                false
            }
            // From before an explicit move.
            PlayerEvent::Started { .. }
            | PlayerEvent::Failed { .. }
            | PlayerEvent::Ended { .. } => false,
            PlayerEvent::Command(command) => {
                self.run(core, command).await;
                false
            }
        }
    }

    fn on_started(&self, core: &mut Core, id: u64) -> bool {
        let Some(entry) = core.find(id) else {
            return false;
        };
        core.fails = 0;
        if core.playing == Some(id) {
            // The explicit move's own start: the tracklist is there already.
            core.prune(id);
            if core.tracklist.current() == Some(entry.track) {
                self.emit(PlaybackEvent::Started(entry.track));
            }
            return false;
        }
        if !Self::follow_to(core, &entry) {
            return false;
        }
        core.prune(id);
        self.emit(PlaybackEvent::Started(entry.track));
        true
    }

    fn on_failed(&self, core: &mut Core, id: u64, reason: String) -> bool {
        let Some(entry) = core.find(id) else {
            return false;
        };
        self.emit(PlaybackEvent::Failed {
            track: entry.track,
            reason,
        });
        core.fails += 1;
        let moved = core.playing != Some(id) && Self::follow_to(core, &entry);
        if moved {
            core.prune(id);
        }
        if core.fails >= core.budget() {
            // Nothing plays: do not go round again.
            Self::stop_player(core);
            return false;
        }
        moved
    }

    /// The window ran out. If the tracklist has more, it goes on.
    async fn on_ended(&self, core: &mut Core, id: u64) {
        let Some(entry) = core.find(id) else {
            return;
        };
        if core.playing != Some(id) && !Self::follow_to(core, &entry) {
            return;
        }
        core.prune(id);
        if core.fails >= core.budget() {
            core.status = PlayerState::Stopped;
            return;
        }
        let intent = core.status;
        if core.tracklist.repeat() == Repeat::One {
            self.window(core, Mode::Fresh).await;
        } else if core.tracklist.next().is_some() {
            self.window(core, Mode::Forward).await;
        } else {
            core.status = PlayerState::Stopped;
            return;
        }
        // A paused player keeps its new window ready for `Play`.
        if intent == PlayerState::Playing && core.playing.is_some() {
            core.player.play();
        }
    }

    /// The player went on by itself to `entry`: the tracklist is put on its
    /// track. The player's choice is the truth; what the user inserted
    /// meanwhile stays ahead. False for an entry that cannot be reached by
    /// going on (the player does not go back).
    fn follow_to(core: &mut Core, entry: &Entry) -> bool {
        match entry.kind {
            Kind::RepeatCopy => {}
            Kind::Ahead => {
                let tracklist = &mut core.tracklist;
                let ahead = tracklist.upcoming(SEARCH);
                match ahead.iter().position(|track| *track == entry.track) {
                    Some(0) => {
                        tracklist.next();
                    }
                    found => {
                        // An edit changed what is ahead: take the track out
                        // of where it is, and put it under the head.
                        if let Some(index) = found {
                            let added = tracklist.added().len();
                            if index < added {
                                tracklist.remove_added(index);
                            } else if let Some(head) = tracklist.head() {
                                let position = head + 1 + (index - added);
                                if tracklist.get(position) == Some(entry.track) {
                                    tracklist.remove(position);
                                }
                            }
                        }
                        tracklist.play_track(entry.track);
                    }
                }
            }
            Kind::Previous | Kind::Current => return false,
        }
        core.playing = Some(entry.id);
        true
    }

    fn stop_player(core: &mut Core) {
        core.player.stop();
        core.playing = None;
        core.windows.clear();
        core.fails = 0;
        core.status = PlayerState::Stopped;
    }

    fn fresh_id(core: &mut Core) -> u64 {
        let id = core.next_id;
        core.next_id += 1;
        id
    }

    /// Gives the player the window of the tracklist. A track whose file is
    /// gone is forgotten and reported, and the window is built again.
    async fn window(&self, core: &mut Core, mut mode: Mode) {
        loop {
            let Some(current) = core.tracklist.current() else {
                Self::stop_player(core);
                return;
            };
            if mode == Mode::Refill {
                // The current track may have changed under us (forgotten).
                let same = core
                    .playing
                    .and_then(|id| core.find(id))
                    .is_some_and(|entry| entry.track == current);
                if !same {
                    mode = Mode::Fresh;
                }
            }

            let mut plan: Vec<(TrackId, Kind)> = core
                .tracklist
                .recent(1)
                .into_iter()
                .map(|track| (track, Kind::Previous))
                .collect();
            let index = plan.len();
            plan.push((current, Kind::Current));
            if core.tracklist.repeat() == Repeat::One {
                plan.extend([(current, Kind::RepeatCopy); NEXT]);
            } else {
                let ahead = core.tracklist.upcoming(NEXT);
                plan.extend(ahead.into_iter().map(|track| (track, Kind::Ahead)));
            }

            let mut items: Vec<Item> = Vec::with_capacity(plan.len());
            let mut missing = None;
            for (track, _) in &plan {
                if let Some(item) = items.iter().find(|item| item.track == *track) {
                    items.push(item.clone());
                } else if let Some(item) = self.tracks.item(*track).await {
                    items.push(item);
                } else {
                    missing = Some(*track);
                    break;
                }
            }
            if let Some(track) = missing {
                core.tracklist.forget(track);
                self.emit(PlaybackEvent::Missing(track));
                continue;
            }

            // The window the player plays from, and where it is in it: the
            // entries around the current one may keep their ids.
            let (old, anchor) = Self::anchor(core, mode, current);
            let current_id = match (mode, anchor) {
                (Mode::Refill, _) => core.playing.expect("a refill needs the playing entry"),
                (_, Some(anchor)) => old[anchor].id,
                _ => Self::fresh_id(core),
            };
            let mut used = vec![false; old.len()];
            if let Some(anchor) = anchor {
                used[anchor] = true;
            }
            let mut entries = Vec::with_capacity(plan.len());
            for (position, (track, kind)) in plan.iter().enumerate() {
                let id = if position == index {
                    current_id
                } else {
                    let reused = anchor.and_then(|anchor| {
                        let candidates: Box<dyn Iterator<Item = usize>> = if position < index {
                            // The nearest before.
                            Box::new((0..anchor).rev())
                        } else {
                            Box::new(anchor + 1..old.len())
                        };
                        candidates.into_iter().find(|&other| {
                            let entry = &old[other];
                            !used[other]
                                && entry.track == *track
                                && match kind {
                                    Kind::Previous => true,
                                    Kind::Ahead => entry.kind == Kind::Ahead,
                                    Kind::RepeatCopy => entry.kind == Kind::RepeatCopy,
                                    Kind::Current => false,
                                }
                        })
                    });
                    match reused {
                        Some(other) => {
                            used[other] = true;
                            old[other].id
                        }
                        None => Self::fresh_id(core),
                    }
                };
                entries.push(Entry {
                    id,
                    track: *track,
                    kind: *kind,
                });
            }
            for (item, entry) in items.iter_mut().zip(&entries) {
                item.id = entry.id;
            }

            if mode != Mode::Refill {
                // An explicit move: what the player says from now on is of
                // a new generation.
                core.generation += 1;
                core.windows.clear();
                core.playing = Some(current_id);
            }
            core.windows.push_back(entries);
            while core.windows.len() > WINDOWS_MAX {
                core.windows.pop_front();
            }
            core.player.set_window(Window {
                items,
                current: index,
                if_playing: (mode == Mode::Refill).then_some(current_id),
                generation: core.generation,
            });
            return;
        }
    }

    /// The newest window holding the entry the player plays, and the
    /// position in it of the entry that becomes current: the playing one
    /// for a refill, the one next to it for a move forward or back (if it
    /// is the new current track).
    fn anchor(core: &Core, mode: Mode, current: TrackId) -> (Vec<Entry>, Option<usize>) {
        let Some(playing) = core.playing else {
            return (Vec::new(), None);
        };
        let Some(window) = core
            .windows
            .iter()
            .rev()
            .find(|window| window.iter().any(|entry| entry.id == playing))
        else {
            return (Vec::new(), None);
        };
        let at = window.iter().position(|entry| entry.id == playing);
        let anchor = match (mode, at) {
            (Mode::Refill, at) => at,
            (Mode::Forward, Some(at)) => Some(at + 1),
            (Mode::Back, Some(at)) => at.checked_sub(1),
            _ => None,
        }
        .filter(|&anchor| {
            anchor < window.len() && (mode == Mode::Refill || window[anchor].track == current)
        });
        (window.clone(), anchor)
    }

    /// A move to a new current track: set the window, and play if asked
    /// (from a stopped player, from the beginning).
    async fn start(&self, core: &mut Core, play: bool, mode: Mode) {
        core.fails = 0;
        if play && (core.playing.is_none() || core.status == PlayerState::Stopped) {
            core.player.stop();
            core.playing = None;
        }
        let mode = if core.playing.is_none() {
            Mode::Fresh
        } else {
            mode
        };
        self.window(core, mode).await;
        if play && core.playing.is_some() {
            core.player.play();
            core.status = PlayerState::Playing;
        }
    }

    /// An edit that leaves the current track playing: only the upcoming
    /// items may change.
    async fn refresh(&self, core: &mut Core) {
        if core.playing.is_some() {
            self.window(core, Mode::Refill).await;
        }
    }

    async fn run(&self, core: &mut Core, command: Command) {
        match command {
            Command::PlayList {
                tracks,
                start,
                shuffle,
            } => {
                if core.tracklist.play_list(tracks, start, shuffle).is_some() {
                    self.start(core, true, Mode::Fresh).await;
                }
            }
            Command::PlayTrack(track) => {
                core.tracklist.play_track(track);
                self.start(core, true, Mode::Fresh).await;
            }
            Command::Jump(position) => {
                if core.tracklist.jump(position).is_some() {
                    self.start(core, true, Mode::Fresh).await;
                }
            }
            Command::JumpAdded(index) => {
                if core.tracklist.jump_added(index).is_some() {
                    self.start(core, true, Mode::Fresh).await;
                }
            }
            Command::Next => {
                if core.tracklist.next().is_some() {
                    self.start(core, false, Mode::Forward).await;
                } else {
                    Self::stop_player(core);
                }
            }
            Command::Previous => {
                if core.player.position_ms() > RESTART_AFTER_MS {
                    core.player.seek(0);
                } else if core.tracklist.previous().is_some() {
                    self.start(core, false, Mode::Back).await;
                } else {
                    core.player.seek(0);
                }
            }
            Command::PlayNext(tracks) => {
                core.tracklist.play_next(&tracks);
                self.refresh(core).await;
            }
            Command::AddToQueue(tracks) => {
                core.tracklist.add_to_queue(&tracks);
                self.refresh(core).await;
            }
            Command::Swap(a, b) => {
                core.tracklist.swap(a, b);
                self.refresh(core).await;
            }
            Command::Remove(position) => {
                core.tracklist.remove(position);
                self.refresh(core).await;
            }
            Command::SwapAdded(a, b) => {
                core.tracklist.swap_added(a, b);
                self.refresh(core).await;
            }
            Command::RemoveAdded(index) => {
                core.tracklist.remove_added(index);
                self.refresh(core).await;
            }
            Command::ClearAdded => {
                core.tracklist.clear_added();
                self.refresh(core).await;
            }
            Command::Forget(track) => {
                core.tracklist.forget(track);
                self.refresh(core).await;
            }
            Command::SetShuffle(seed) => {
                core.tracklist.set_shuffle(seed);
                self.refresh(core).await;
            }
            Command::SetRepeat(repeat) => {
                core.tracklist.set_repeat(repeat);
                self.refresh(core).await;
            }
            Command::Clear => {
                core.tracklist.clear();
                Self::stop_player(core);
            }
            Command::Play => {
                if core.playing.is_some() && core.status != PlayerState::Stopped {
                    core.player.play();
                    core.status = PlayerState::Playing;
                } else if core.tracklist.current().is_some() {
                    self.start(core, true, Mode::Fresh).await;
                }
            }
            Command::Pause => {
                core.player.pause();
                if core.status == PlayerState::Playing {
                    core.status = PlayerState::Paused;
                }
            }
            Command::Toggle => {
                let next = if core.status == PlayerState::Playing {
                    Command::Pause
                } else {
                    Command::Play
                };
                Box::pin(self.run(core, next)).await;
            }
            Command::Seek(position_ms) => core.player.seek(position_ms),
            Command::Stop => Self::stop_player(core),
        }
    }
}

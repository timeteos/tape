//! `Playback`: the tracklist and the commands, driving the platform's
//! player (ADR 0007, sections 2 to 4).
//!
//! The player is given a window of a few items and moves through it by
//! itself. `Playback` follows what it reports and keeps the tracklist on
//! the track that plays, so the window can be moved forward.
//!
//! Every entry of a window has an id. `Playback` remembers, for the ids it
//! gave, which track they are and how many tracklist moves separate them
//! from the current one (`steps`): a `Started` of an entry `d` steps ahead
//! means the player advanced `d` entries by itself, and the tracklist
//! moves `d` times. A window that only refills (the player is on item `p`)
//! is applied by the player only if it still plays `p`; one that moves is
//! applied always. `Playback` never calls a player or `Tracks` from inside
//! them: its lock is held.

use std::collections::HashMap;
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
/// Entries this far behind the current one are forgotten.
const KEEP_BEHIND: i64 = 3;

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
    /// An explicit move (next, previous) where the new current track, and
    /// those around it, may be entries the player has ready: they keep
    /// their ids.
    Reuse,
    /// The player plays the entry `playing`: the window is refilled around
    /// it, and dropped by the player if it has moved on.
    Refill,
}

/// An entry of the last window built.
#[derive(Clone)]
struct Entry {
    id: u64,
    track: TrackId,
    /// Tracklist moves from the current track to this entry.
    steps: i64,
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
    /// The last window built, in order.
    last: Vec<Entry>,
    /// Every id given since the last explicit move, with its track and
    /// steps (windows the player dropped included: the player may have gone
    /// on into them).
    known: HashMap<u64, (TrackId, i64)>,
    /// The number of the last explicit move. Events of an older one are
    /// from before it.
    generation: u64,
    /// Failures since the last `Started`.
    fails: usize,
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
                last: Vec::new(),
                known: HashMap::new(),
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
                self.on_started(core, id).await
            }
            PlayerEvent::Failed {
                id,
                reason,
                generation,
            } if generation == core.generation => self.on_failed(core, id, reason).await,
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

    async fn on_started(&self, core: &mut Core, id: u64) -> bool {
        let Some(&(track, steps)) = core.known.get(&id) else {
            return false;
        };
        core.fails = 0;
        if core.playing == Some(id) {
            // The explicit move's own start: the tracklist is there already.
            self.emit(PlaybackEvent::Started(track));
            return false;
        }
        if steps < 0 {
            return false;
        }
        if self.follow_to(core, id, track, steps).await {
            self.emit(PlaybackEvent::Started(track));
            return true;
        }
        false
    }

    async fn on_failed(&self, core: &mut Core, id: u64, reason: String) -> bool {
        let Some(&(track, steps)) = core.known.get(&id) else {
            return false;
        };
        core.fails += 1;
        self.emit(PlaybackEvent::Failed { track, reason });
        if core.playing != Some(id) && steps > 0 {
            // The player tried it: the tracklist goes there too.
            return self.follow_to(core, id, track, steps).await;
        }
        false
    }

    /// The player went on by itself to the entry `id` (`track`, `steps`
    /// ahead): the tracklist moves there. False if it could not, and the
    /// tracklist's next track was put in a window instead.
    async fn follow_to(&self, core: &mut Core, id: u64, track: TrackId, steps: i64) -> bool {
        let moves = if steps == 0 {
            // A copy of the current track (repeat one).
            Some(0)
        } else {
            let steps = steps as usize;
            let ahead = core.tracklist.upcoming(steps);
            if ahead.len() == steps && ahead.last() == Some(&track) {
                Some(steps)
            } else {
                // An edit changed what is ahead since that window: the
                // player's choice wins.
                core.tracklist
                    .upcoming(SEARCH)
                    .iter()
                    .position(|t| *t == track)
                    .map(|index| index + 1)
            }
        };
        let Some(moves) = moves else {
            // Not there at all: start over from what the tracklist has.
            if core.tracklist.next().is_some() {
                Self::rebase(core, 1);
                self.window(core, Mode::Reuse).await;
                if core.status == PlayerState::Playing {
                    core.player.play();
                }
            } else {
                Self::stop_player(core);
            }
            return false;
        };
        for _ in 0..moves {
            core.tracklist.next();
        }
        Self::rebase(core, moves as i64);
        core.known.insert(id, (track, 0));
        core.playing = Some(id);
        true
    }

    /// The window ran out. If the tracklist has more, it goes on.
    async fn on_ended(&self, core: &mut Core, id: u64) {
        if core.playing != Some(id) || core.status != PlayerState::Playing {
            return;
        }
        let tracks = core.tracklist.len() + core.tracklist.added().len();
        if core.fails >= tracks {
            // Nothing plays: do not go round again.
            core.status = PlayerState::Stopped;
            return;
        }
        if core.tracklist.repeat() == Repeat::One {
            self.window(core, Mode::Fresh).await;
        } else if core.tracklist.next().is_some() {
            Self::rebase(core, 1);
            self.window(core, Mode::Reuse).await;
        } else {
            core.status = PlayerState::Stopped;
            return;
        }
        if core.playing.is_some() {
            core.player.play();
        }
    }

    /// The tracklist's head moved by `moves`: the steps of what we know
    /// follow.
    fn rebase(core: &mut Core, moves: i64) {
        for entry in &mut core.last {
            entry.steps -= moves;
        }
        for (_, steps) in core.known.values_mut() {
            *steps -= moves;
        }
    }

    fn stop_player(core: &mut Core) {
        core.player.stop();
        core.playing = None;
        core.last.clear();
        core.known.clear();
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
                    .and_then(|id| core.known.get(&id))
                    .is_some_and(|(track, _)| *track == current);
                if !same {
                    mode = Mode::Fresh;
                }
            }

            let mut plan: Vec<(TrackId, i64)> = core
                .tracklist
                .recent(1)
                .into_iter()
                .map(|track| (track, -1))
                .collect();
            let index = plan.len();
            plan.push((current, 0));
            if core.tracklist.repeat() == Repeat::One {
                plan.extend([(current, 0); NEXT]);
            } else {
                let ahead = core.tracklist.upcoming(NEXT);
                plan.extend(ahead.into_iter().zip(1..));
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

            // Which entry of the last window is the current one: the
            // others around it may keep their ids.
            let anchor = match mode {
                Mode::Fresh => None,
                Mode::Refill => core
                    .playing
                    .and_then(|id| core.last.iter().position(|entry| entry.id == id)),
                Mode::Reuse => core
                    .last
                    .iter()
                    .position(|entry| entry.steps == 0 && entry.track == current),
            };
            if mode != Mode::Refill {
                // An explicit move: what the player says from now on is of
                // a new generation, and the ids of the old ones are no use.
                core.generation += 1;
                core.known.clear();
            }
            let old = std::mem::take(&mut core.last);
            let mut used = vec![false; old.len()];
            let current_id = match (mode, anchor) {
                (Mode::Refill, _) => core.playing.expect("a refill needs the playing entry"),
                (_, Some(anchor)) => old[anchor].id,
                _ => Self::fresh_id(core),
            };
            if let Some(anchor) = anchor {
                used[anchor] = true;
            }
            let mut entries = Vec::with_capacity(plan.len());
            for (position, (track, steps)) in plan.iter().enumerate() {
                let id = if position == index {
                    current_id
                } else {
                    let reused = anchor.and_then(|anchor| {
                        (0..old.len()).find(|&other| {
                            !used[other]
                                && (other < anchor) == (position < index)
                                && old[other].track == *track
                                && old[other].steps == *steps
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
                    steps: *steps,
                });
            }
            for entry in &entries {
                core.known.insert(entry.id, (entry.track, entry.steps));
            }
            core.known.retain(|_, (_, steps)| *steps >= -KEEP_BEHIND);
            for (item, entry) in items.iter_mut().zip(&entries) {
                item.id = entry.id;
            }
            core.last = entries;

            if mode != Mode::Refill {
                core.playing = Some(current_id);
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

    /// A move to a new current track: set the window, and play if asked
    /// (from a stopped player, from the beginning).
    async fn start(&self, core: &mut Core, play: bool, mode: Mode) {
        if play && (core.playing.is_none() || core.status == PlayerState::Stopped) {
            core.player.stop();
            core.playing = None;
        }
        core.fails = 0;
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
                    Self::rebase(core, 1);
                    self.start(core, false, Mode::Reuse).await;
                } else {
                    Self::stop_player(core);
                }
            }
            Command::Previous => {
                if core.player.position_ms() > RESTART_AFTER_MS {
                    core.player.seek(0);
                } else if core.tracklist.previous().is_some() {
                    Self::rebase(core, -1);
                    self.start(core, false, Mode::Reuse).await;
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

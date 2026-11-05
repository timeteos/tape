//! `Playback`: the tracklist and the commands, driving the platform's
//! player (ADR 0007, sections 2 to 4).
//!
//! The player is given a window of a few items and moves through it by
//! itself. The tracklist follows what is heard: when the player reports an
//! entry started, the tracklist is put on it, whatever the app did to the
//! tracklist meanwhile (what the user inserted stays ahead).
//!
//! What identifies an entry is in the tracklist itself: it holds
//! [`Occurrence`]s, a track with an id of its own, so a track twice in a
//! list is two entries. The id of an occurrence is the id of its item in
//! the window. A window that refills (the player is on item `p`) is applied
//! by the player only if it still plays `p`; one that moves is applied
//! always and starts a new generation, so what the player said before it is
//! ignored. `Playback` never calls a player or `Tracks` from inside them:
//! its lock is held.

use std::collections::{HashSet, VecDeque};
use std::sync::{Arc, Weak};

use tape_core::ops::TrackId;
use tape_tracklist::Place;
use tokio::sync::{Mutex, broadcast, mpsc, watch};

use crate::{Command, Item, Player, PlayerEvent, PlayerState, Repeat, Tracklist, Tracks, Window};

/// How many tracks after the current one the player is given.
const NEXT: usize = 2;
/// "Previous" restarts the current track if it has played more than this.
const RESTART_AFTER_MS: u64 = 3000;

/// An entry of the tracklist: a track, and the id of this occurrence of it
/// (a list holding a track twice has two occurrences, with different ids).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Occurrence {
    pub track: TrackId,
    pub id: u64,
}

/// What `Playback` publishes on every change.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct PlaybackState {
    pub status: PlayerState,
    /// Temporarily silenced by the system, independently of user intent.
    pub interrupted: bool,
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
    Started {
        track: TrackId,
        duration_ms: Option<u64>,
    },
    /// User intent changed. Ordered with Started and Interrupted.
    Status(PlayerState),
    /// Temporary system silence changed, independently of user intent.
    Interrupted(bool),
    /// The file of `track` is not here: it was forgotten from the tracklist.
    Missing(TrackId),
    /// The player could not play `track` and went on.
    Failed { track: TrackId, reason: String },
}

/// An entry of a window sent to the player.
#[derive(Clone)]
struct Entry {
    /// The id of the item: the occurrence's, unless it appears twice in the
    /// window (the end of a list that repeats), or is a copy.
    id: u64,
    occurrence: Occurrence,
    /// A copy of the current track under `Repeat::One`: the tracklist
    /// stays where it is when the player gets to it.
    copy: bool,
    duration_ms: Option<u64>,
}

struct Core {
    tracklist: Tracklist<Occurrence>,
    player: Box<dyn Player>,
    /// What the app asked for (and the end of the tracklist): the player
    /// tells nothing of it.
    status: PlayerState,
    next_id: u64,
    /// The entry we believe the player plays.
    playing: Option<u64>,
    /// The windows the player may report entries of, by `seq`, oldest
    /// first: the latest one it acknowledged as applied, and those sent
    /// after it that it has not acknowledged yet (in flight). An entry the
    /// user has since removed from the tracklist can still be reported.
    windows: VecDeque<(u64, Vec<Entry>)>,
    /// The number of the last window sent.
    seq: u64,
    /// The refill sent and not acknowledged yet: at most one is in flight.
    refill_in_flight: Option<u64>,
    /// A refill was wanted while one was in flight: one fresh refill is
    /// sent when it is acknowledged.
    refill_wanted: bool,
    /// The number of the last explicit move. Events of an older one are
    /// from before it.
    generation: u64,
    /// Failures since the last start.
    fails: usize,
    /// The player died or this session was explicitly closed. Nothing
    /// plays and later commands are ignored, including system controls.
    dead: bool,
    interrupted: bool,
}

impl Core {
    /// The entry `id`, as the newest window holding it has it.
    fn find(&self, id: u64) -> Option<Entry> {
        self.windows
            .iter()
            .rev()
            .find_map(|(_, window)| window.iter().find(|entry| entry.id == id))
            .cloned()
    }

    /// The player handled the window `seq`. If it applied it, the older
    /// ones are not played from any more; if it dropped it, nobody plays
    /// from it.
    fn acknowledge(&mut self, seq: u64, applied: bool) {
        if applied {
            self.windows.retain(|(other, _)| *other >= seq);
        } else {
            self.windows.retain(|(other, _)| *other != seq);
        }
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
    closing: watch::Sender<bool>,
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
                seq: 0,
                refill_in_flight: None,
                refill_wanted: false,
                generation: 0,
                fails: 0,
                dead: false,
                interrupted: false,
            }),
            state: watch::channel(PlaybackState::default()).0,
            events: broadcast::channel(64).0,
            tracks,
            closing: watch::channel(false).0,
        });
        tokio::spawn(follow(Arc::downgrade(&inner), events));
        Playback { inner }
    }

    pub async fn command(&self, command: Command) {
        let mut core = self.inner.core.lock().await;
        let mut closing = self.inner.closing.subscribe();
        tokio::select! {
            biased;
            _ = closing.wait_for(|closed| *closed) => {},
            _ = self.inner.run(&mut core, command) => {},
        }
        if *closing.borrow() {
            self.inner.close_core(&mut core);
        }
        self.inner.publish(&core);
    }

    /// Permanently stop this playback session. Unlike a user Stop, later
    /// commands (including system controls) cannot resume it through a clone.
    pub async fn close(&self) {
        // A command may hold core while awaiting Tracks. Cancel that lookup
        // before waiting for the lock; platform Player calls never block.
        self.inner.closing.send_replace(true);
        let mut core = self.inner.core.lock().await;
        self.inner.close_core(&mut core);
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

    /// Reads the tracklist (for the UI: entries, added, upcoming...). Its
    /// entries are [`Occurrence`]s: `.track` is the track.
    pub async fn tracklist<R>(&self, read: impl FnOnce(&Tracklist<Occurrence>) -> R) -> R {
        read(&self.inner.core.lock().await.tracklist)
    }

    /// The position in the current track, read from the player when it is
    /// shown: nothing polls.
    pub async fn position_ms(&self) -> u64 {
        self.inner.core.lock().await.player.position_ms()
    }

    /// The player died (its event channel closed), or this session was
    /// explicitly closed. Commands are ignored; resumption needs a new Playback.
    pub async fn is_dead(&self) -> bool {
        self.inner.core.lock().await.dead
    }

    /// How many windows are retained, and how many entries in them
    /// (tests: it stays small).
    #[doc(hidden)]
    pub async fn retained(&self) -> (usize, usize) {
        let core = self.inner.core.lock().await;
        let entries = core.windows.iter().map(|(_, window)| window.len()).sum();
        (core.windows.len(), entries)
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
        let mut closing = inner.closing.subscribe();
        tokio::select! {
            biased;
            _ = closing.wait_for(|closed| *closed) => {},
            _ = async {
                let mut moved = inner.on_event(&mut core, event).await;
                while let Ok(event) = events.try_recv() {
                    moved |= inner.on_event(&mut core, event).await;
                }
                if moved {
                    inner.refill(&mut core).await;
                }
            } => {},
        }
        if *closing.borrow() {
            inner.close_core(&mut core);
            inner.publish(&core);
            return;
        }
        inner.publish(&core);
    }
    // The channel closed: the player is gone.
    if let Some(inner) = inner.upgrade() {
        let mut core = inner.core.lock().await;
        inner.forget_player(&mut core);
        core.dead = true;
        inner.set_interrupted(&mut core, false);
        inner.publish(&core);
    }
}

impl Inner {
    fn close_core(&self, core: &mut Core) {
        if !core.dead {
            self.stop_player(core);
            core.dead = true;
        }
    }

    fn publish(&self, core: &Core) {
        let new = PlaybackState {
            status: core.status,
            interrupted: core.interrupted,
            current: core.tracklist.current().map(|o| o.track),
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

    fn set_status(&self, core: &mut Core, status: PlayerState) {
        if core.status != status {
            core.status = status;
            self.emit(PlaybackEvent::Status(status));
        }
    }

    fn set_interrupted(&self, core: &mut Core, interrupted: bool) {
        if core.interrupted != interrupted {
            core.interrupted = interrupted;
            self.emit(PlaybackEvent::Interrupted(interrupted));
        }
    }

    fn emit(&self, event: PlaybackEvent) {
        // Nobody may be listening.
        let _ = self.events.send(event);
    }

    /// New occurrences of `tracks`, one id each.
    fn occurrences(core: &mut Core, tracks: &[TrackId]) -> Vec<Occurrence> {
        tracks
            .iter()
            .map(|track| Occurrence {
                track: *track,
                id: Self::fresh_id(core),
            })
            .collect()
    }

    /// True if the tracklist followed the player: the window must be
    /// refilled.
    async fn on_event(&self, core: &mut Core, event: PlayerEvent) -> bool {
        if core.dead {
            return false;
        }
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
            PlayerEvent::Window { seq, applied } => {
                core.acknowledge(seq, applied);
                if core.refill_in_flight == Some(seq) {
                    core.refill_in_flight = None;
                    if core.refill_wanted && core.playing.is_some() {
                        // One refill, from the tracklist as it is now.
                        self.window(core, true).await;
                    }
                }
                false
            }
            // From before an explicit move.
            PlayerEvent::Started { .. }
            | PlayerEvent::Failed { .. }
            | PlayerEvent::Ended { .. } => false,
            PlayerEvent::Interrupted(interrupted) => {
                self.set_interrupted(core, interrupted);
                false
            }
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
            if core.tracklist.current() == Some(entry.occurrence) {
                self.emit(PlaybackEvent::Started {
                    track: entry.occurrence.track,
                    duration_ms: entry.duration_ms,
                });
            }
            return false;
        }
        Self::follow_to(core, &entry);
        self.emit(PlaybackEvent::Started {
            track: entry.occurrence.track,
            duration_ms: entry.duration_ms,
        });
        true
    }

    fn on_failed(&self, core: &mut Core, id: u64, reason: String) -> bool {
        let Some(entry) = core.find(id) else {
            return false;
        };
        self.emit(PlaybackEvent::Failed {
            track: entry.occurrence.track,
            reason,
        });
        core.fails += 1;
        let moved = core.playing != Some(id);
        if moved {
            Self::follow_to(core, &entry);
        }
        if core.fails >= core.budget() {
            // Nothing plays: do not go round again.
            self.stop_player(core);
            return false;
        }
        moved
    }

    /// The window ran out. If the tracklist has more, it goes on.
    async fn on_ended(&self, core: &mut Core, id: u64) {
        let Some(entry) = core.find(id) else {
            return;
        };
        if core.playing != Some(id) {
            Self::follow_to(core, &entry);
        }
        if core.fails >= core.budget() {
            self.set_status(core, PlayerState::Stopped);
            return;
        }
        let intent = core.status;
        // One track again and again: the same occurrence starts over.
        if core.tracklist.repeat() == Repeat::One || core.tracklist.next().is_some() {
            self.window(core, false).await;
        } else {
            self.set_status(core, PlayerState::Stopped);
            return;
        }
        // A paused player keeps its new window ready for `Play`.
        if intent == PlayerState::Playing && core.playing.is_some() {
            core.player.play();
        }
    }

    /// The player went on by itself to `entry`: the tracklist is put on its
    /// occurrence, wherever it is now. The player's choice is the truth;
    /// what the user inserted meanwhile stays ahead.
    fn follow_to(core: &mut Core, entry: &Entry) {
        if !entry.copy {
            let occurrence = entry.occurrence;
            let tracklist = &mut core.tracklist;
            match tracklist.find(occurrence) {
                Some(Place::Added(index)) => {
                    tracklist.remove_added(index);
                    tracklist.play_track(occurrence);
                }
                Some(Place::Tape(position)) => {
                    let head = tracklist.head().unwrap_or(0);
                    if position <= head {
                        // Behind: the list went round, or it was swapped
                        // behind. (At the head, it is there already.)
                        if position != head {
                            tracklist.jump(position);
                        }
                    } else if position == head + 1 && tracklist.added().is_empty() {
                        tracklist.next();
                    } else {
                        tracklist.remove(position);
                        tracklist.play_track(occurrence);
                    }
                }
                // The user removed it meanwhile: it is heard, so it is on
                // the tape again, once.
                None => tracklist.play_track(occurrence),
            }
        }
        core.playing = Some(entry.id);
    }

    fn stop_player(&self, core: &mut Core) {
        core.player.stop();
        self.forget_player(core);
    }

    /// Nothing plays, and nothing the player said is of use.
    fn forget_player(&self, core: &mut Core) {
        core.playing = None;
        core.windows.clear();
        core.refill_in_flight = None;
        core.refill_wanted = false;
        core.fails = 0;
        self.set_status(core, PlayerState::Stopped);
        self.set_interrupted(core, false);
    }

    fn fresh_id(core: &mut Core) -> u64 {
        let id = core.next_id;
        core.next_id += 1;
        id
    }

    /// Gives the player the window of the tracklist. A track whose file is
    /// gone is forgotten and reported, and the window is built again.
    /// `refill`: the player plays `playing`, the window is around it and
    /// dropped by the player if it has moved on. Otherwise the move is
    /// explicit.
    async fn window(&self, core: &mut Core, mut refill: bool) {
        loop {
            let Some(current) = core.tracklist.current() else {
                self.stop_player(core);
                return;
            };
            if refill {
                // The current track may have changed under us (forgotten).
                let same = core
                    .playing
                    .and_then(|id| core.find(id))
                    .is_some_and(|entry| entry.occurrence == current);
                if !same {
                    refill = false;
                }
            }

            let mut plan: Vec<(Occurrence, bool)> = core
                .tracklist
                .recent(1)
                .into_iter()
                .map(|occurrence| (occurrence, false))
                .collect();
            let index = plan.len();
            plan.push((current, false));
            if core.tracklist.repeat() == Repeat::One {
                plan.extend([(current, true); NEXT]);
            } else {
                let ahead = core.tracklist.upcoming(NEXT);
                plan.extend(ahead.into_iter().map(|occurrence| (occurrence, false)));
            }

            let mut items: Vec<Item> = Vec::with_capacity(plan.len());
            let mut missing = None;
            for (occurrence, _) in &plan {
                let track = occurrence.track;
                if let Some(item) = items.iter().find(|item| item.track == track) {
                    items.push(item.clone());
                } else if let Some(item) = self.tracks.item(track).await {
                    items.push(item);
                } else {
                    missing = Some(track);
                    break;
                }
            }
            if let Some(track) = missing {
                core.tracklist.forget_matching(|o| o.track == track);
                self.emit(PlaybackEvent::Missing(track));
                continue;
            }

            // Copies the player has ready keep their ids: those after the
            // entry it plays.
            let mut spare: VecDeque<u64> = VecDeque::new();
            if refill
                && let Some(window) = core
                    .windows
                    .iter()
                    .rev()
                    .map(|(_, window)| window)
                    .find(|window| window.iter().any(|entry| Some(entry.id) == core.playing))
            {
                let at = window
                    .iter()
                    .position(|entry| Some(entry.id) == core.playing)
                    .unwrap_or(0);
                spare.extend(window[at + 1..].iter().filter(|e| e.copy).map(|e| e.id));
            }
            let current_id = if refill {
                core.playing.expect("a refill needs the playing entry")
            } else {
                current.id
            };
            let mut used = HashSet::from([current_id]);
            let mut entries = Vec::with_capacity(plan.len());
            for (position, (occurrence, copy)) in plan.iter().enumerate() {
                let id = if position == index {
                    current_id
                } else if *copy {
                    spare.pop_front().unwrap_or_else(|| Self::fresh_id(core))
                } else if used.contains(&occurrence.id) {
                    // Twice in the window (the list went round).
                    Self::fresh_id(core)
                } else {
                    occurrence.id
                };
                used.insert(id);
                entries.push(Entry {
                    id,
                    occurrence: *occurrence,
                    duration_ms: items[position].duration_ms,
                    copy: *copy || (position == index && refill && current_id != current.id),
                });
            }
            for (item, entry) in items.iter_mut().zip(&entries) {
                item.id = entry.id;
            }

            if !refill {
                // An explicit move: what the player says from now on is of
                // a new generation.
                core.generation += 1;
                core.windows.clear();
                core.playing = Some(current_id);
            }
            core.seq += 1;
            core.refill_wanted = false;
            core.refill_in_flight = refill.then_some(core.seq);
            core.windows.push_back((core.seq, entries));
            core.player.set_window(Window {
                seq: core.seq,
                items,
                current: index,
                if_playing: refill.then_some(current_id),
                generation: core.generation,
            });
            return;
        }
    }

    /// A move to a new current track: set the window, and play if asked
    /// (from a stopped player, from the beginning).
    async fn start(&self, core: &mut Core, play: bool) {
        core.fails = 0;
        if play && (core.playing.is_none() || core.status == PlayerState::Stopped) {
            core.player.stop();
            core.playing = None;
        }
        let before = core.playing;
        self.window(core, false).await;
        if play && core.playing.is_some() {
            if core.playing == before {
                // The same entry (a jump to the head): start it over.
                core.player.seek(0);
                self.emit_restart(core);
            }
            core.player.play();
            self.set_status(core, PlayerState::Playing);
        }
    }

    /// The current track starts over (the player says nothing of it): it is
    /// a new play for the app.
    fn emit_restart(&self, core: &Core) {
        if let Some(current) = core.tracklist.current() {
            self.emit(PlaybackEvent::Started {
                track: current.track,
                duration_ms: core
                    .playing
                    .and_then(|id| core.find(id))
                    .and_then(|entry| entry.duration_ms),
            });
        }
    }

    /// An edit that leaves the current track playing: only the upcoming
    /// items may change.
    async fn refresh(&self, core: &mut Core) {
        self.refill(core).await;
    }

    /// Sends a refill, unless one is in flight: then one is sent when it is
    /// acknowledged, so a player that does not answer is not sent more.
    async fn refill(&self, core: &mut Core) {
        if core.playing.is_none() {
            return;
        }
        if core.refill_in_flight.is_some() {
            core.refill_wanted = true;
        } else {
            self.window(core, true).await;
        }
    }

    async fn run(&self, core: &mut Core, command: Command) {
        if core.dead {
            return;
        }
        match command {
            Command::PlayList {
                tracks,
                start,
                shuffle,
            } => {
                let tracks = Self::occurrences(core, &tracks);
                if core.tracklist.play_list(tracks, start, shuffle).is_some() {
                    self.start(core, true).await;
                }
            }
            Command::PlayTrack(track) => {
                let track = Self::occurrences(core, &[track])[0];
                core.tracklist.play_track(track);
                self.start(core, true).await;
            }
            Command::Jump(position) => {
                if core.tracklist.jump(position).is_some() {
                    self.start(core, true).await;
                }
            }
            Command::JumpAdded(index) => {
                if core.tracklist.jump_added(index).is_some() {
                    self.start(core, true).await;
                }
            }
            Command::Next => {
                if core.tracklist.next().is_some() {
                    self.start(core, false).await;
                } else {
                    self.stop_player(core);
                }
            }
            Command::Previous => {
                if core.player.position_ms() > RESTART_AFTER_MS {
                    core.player.seek(0);
                    self.emit_restart(core);
                } else if core.tracklist.previous().is_some() {
                    self.start(core, false).await;
                } else {
                    core.player.seek(0);
                    self.emit_restart(core);
                }
            }
            Command::PlayNext(tracks) => {
                let tracks = Self::occurrences(core, &tracks);
                core.tracklist.play_next(&tracks);
                self.refresh(core).await;
            }
            Command::AddToQueue(tracks) => {
                let tracks = Self::occurrences(core, &tracks);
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
                core.tracklist.forget_matching(|o| o.track == track);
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
                self.stop_player(core);
            }
            Command::Play => {
                if core.playing.is_some() && core.status != PlayerState::Stopped {
                    core.player.play();
                    self.set_status(core, PlayerState::Playing);
                } else if core.tracklist.current().is_some() {
                    self.start(core, true).await;
                }
            }
            Command::Pause => {
                core.player.pause();
                if core.status == PlayerState::Playing {
                    self.set_status(core, PlayerState::Paused);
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
            Command::Stop => self.stop_player(core),
        }
    }
}

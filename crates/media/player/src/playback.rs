//! `Playback`: the tracklist and the commands, driving the platform's
//! player (ADR 0007, sections 2 to 4).
//!
//! One per open library, for the library's whole life. The platform's player
//! is made lazily, on the first command that starts or queues tracks, and
//! again if it died; a transport command with no live player does nothing,
//! but a seek moves where Play starts the current entry.
//! The player is given a window of a few items and moves through it by
//! itself. The tracklist follows what is heard: when the player reports an
//! entry started, the tracklist is put on it, whatever the app did to the
//! tracklist meanwhile (what the user inserted stays ahead).
//!
//! What identifies an entry is in the tracklist itself: it holds
//! [`Occurrence`]s, a track with an id of its own, so a track twice in a
//! list is two entries. The id of an occurrence is the id of its record in
//! the tracklist (`find_record`) and of its item in the window. A window
//! that refills (the player is on item `p`) is applied by the player only
//! if it still plays `p`; one that moves is applied
//! always and starts a new generation, so what the player said before it is
//! ignored. `Playback` never calls a player, a factory or `Tracks` from
//! inside them: its lock is held.

use std::collections::{HashSet, VecDeque};
use std::sync::{Arc, Weak};
use std::time::Instant;

use tape_core::ops::TrackId;
use tokio::sync::{Mutex, broadcast, mpsc, watch};

use crate::{
    Command, Item, Player, PlayerEvent, PlayerFactory, PlayerState, Repeat, Source, Tracklist,
    Tracks, Window,
};

/// How many tracks after the current one the player is given.
const NEXT: usize = 2;
/// "Previous" restarts the current track if it has played more than this.
const RESTART_AFTER_MS: u64 = 3000;
/// How often the position is saved while playing, for a restart to go on
/// near it if the app is killed. Pausing, seeking and closing save it too.
const SAVE_POSITION_EVERY: std::time::Duration = std::time::Duration::from_secs(10);

/// An entry of the tracklist: a track, and the id of this occurrence of it
/// (a list holding a track twice has two occurrences, with different ids).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct Occurrence {
    #[serde(with = "occurrence_track")]
    pub track: TrackId,
    pub id: u64,
}

/// The position in the current track: `ms` was true at `at`, and it
/// moves while `moving` (playing and not interrupted, set when published).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Position {
    pub ms: u64,
    pub at: Instant,
    pub moving: bool,
}

impl Default for Position {
    fn default() -> Self {
        Self {
            ms: 0,
            at: Instant::now(),
            moving: false,
        }
    }
}

impl Position {
    /// What to show.
    pub fn now(&self) -> u64 {
        if self.moving {
            self.ms.saturating_add(self.at.elapsed().as_millis() as u64)
        } else {
            self.ms
        }
    }
}

/// What `Playback` publishes on every change.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct PlaybackState {
    pub status: PlayerState,
    /// Temporarily silenced by the system, independently of user intent.
    pub interrupted: bool,
    pub current: Option<TrackId>,
    /// Monotonic revision of the current track occurrence in the tracklist,
    /// if any. Bumps on every occurrence change, including revisiting an
    /// earlier occurrence.
    pub current_occurrence: Option<u64>,
    /// The tracklist's version: the UI reads the part it shows when it
    /// changes.
    pub version: u64,
    pub repeat: Repeat,
    /// The position in the current track.
    pub position: Position,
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
    /// The platform's player could not be made: nothing plays.
    Error(String),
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

/// An explicit move waiting for the player's `Window` acknowledgement.
struct PendingMove {
    seq: u64,
    position_ms: u64,
    /// A seek was sent before the player acknowledged this move, so when the
    /// ack arrives `player.position_ms()` may still predate the seek.
    seeked: bool,
}

struct Core {
    tracklist: Tracklist<Occurrence>,
    /// The platform's player, if one is live. `None` before the first play
    /// or queue, and after it died until the next one.
    player: Option<Box<dyn Player>>,
    /// Counts the players made: a follow task only touches the one it was
    /// spawned for.
    player_id: u64,
    /// What the app asked for (and the end of the tracklist): the player
    /// tells nothing of it.
    status: PlayerState,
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
    /// This session was explicitly closed. Nothing plays and later commands
    /// are ignored, including system controls.
    closed: bool,
    interrupted: bool,
    /// An explicit move was just made: the next publish anchors here
    /// instead of reading the player, whose snapshot may not have caught
    /// up yet.
    pending_position: Option<u64>,
    /// An explicit move (`seq`, anchored position in ms) whose `Window`
    /// acknowledgement has not arrived yet: until the player applies that
    /// window, `player.position_ms()` still reads the previous track.
    pending_move: Option<PendingMove>,
    /// The occurrence id last observed as current, paired with a monotonic
    /// revision that advances whenever `tracklist.current()` changes.
    last_occurrence: Option<u64>,
    occurrence_revision: u64,
    /// Where the current entry was left before a restart, or seeked to
    /// while stopped: Play goes on from there. Any other start forgets it.
    resume: Option<(Occurrence, u64)>,
    /// The position is saved once published: paused or interrupted, the
    /// player has just been read.
    save_published: bool,
}

impl Core {
    /// Where the current entry starts from, if it goes on from before a
    /// restart.
    fn resumed(&self) -> Option<u64> {
        self.resume
            .filter(|(occurrence, _)| self.tracklist.current() == Some(*occurrence))
            .map(|(_, ms)| ms)
    }

    /// Synchronizes `last_occurrence` and `occurrence_revision` with
    /// `tracklist.current()`, returning the current revision if an occurrence
    /// is loaded.
    fn sync_occurrence_revision(&mut self) -> Option<u64> {
        let current = self.tracklist.current().map(|o| o.id);
        if current != self.last_occurrence {
            self.last_occurrence = current;
            self.occurrence_revision += 1;
        }
        current.map(|_| self.occurrence_revision)
    }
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
            self.tracklist.len().max(1)
        }
    }
}

/// A command that starts or queues tracks makes the player if there is no
/// live one. A transport command with no live player does nothing.
fn starts_or_queues(command: &Command) -> bool {
    matches!(
        command,
        Command::PlaySource { .. }
            | Command::QueueSource { .. }
            | Command::PlayList { .. }
            | Command::PlayTrack(_)
            | Command::PlayNext(_)
            | Command::AddToQueue(_)
    )
}

/// Commands that only change the tracklist: they apply to a restored
/// tracklist before any native player exists, and do not create one.
fn edits_only(command: &Command) -> bool {
    matches!(
        command,
        Command::Move { .. }
            | Command::Remove(_)
            | Command::ClearQueue
            | Command::Clear
            | Command::Forget(_)
            | Command::SetRepeat(_)
    )
}

struct Inner {
    core: Mutex<Core>,
    state: watch::Sender<PlaybackState>,
    /// Dropped on close, so the event stream ends for subscribers.
    events: std::sync::Mutex<Option<broadcast::Sender<PlaybackEvent>>>,
    tracks: Arc<dyn Tracks>,
    players: Arc<dyn PlayerFactory>,
    closing: watch::Sender<bool>,
}

/// The common part of playing: cheap to clone. One per open library, for the
/// library's whole life.
#[derive(Clone)]
pub struct Playback {
    inner: Arc<Inner>,
}

impl Playback {
    /// Made when the library opens. The platform's player is made on the
    /// first command that starts or queues tracks, and made again if it
    /// died. There is one state channel and one events channel for the life
    /// of the `Playback`, across player re-creations.
    pub fn new(players: Arc<dyn PlayerFactory>, tracks: Arc<dyn Tracks>) -> Self {
        Self::with_tracklist(players, tracks, Tracklist::new())
    }

    /// The platform's factory, for a player of another kind of playing (a
    /// preview) to share it.
    pub fn players(&self) -> Arc<dyn PlayerFactory> {
        self.inner.players.clone()
    }

    pub fn with_tracklist(
        players: Arc<dyn PlayerFactory>,
        tracks: Arc<dyn Tracks>,
        tracklist: Tracklist<Occurrence>,
    ) -> Self {
        let initial_occurrence = tracklist.current().map(|o| o.id);
        let initial_revision = u64::from(initial_occurrence.is_some());
        let resume = tracklist
            .saved_position()
            .filter(|ms| *ms > 0)
            .zip(tracklist.current())
            .map(|(ms, occurrence)| (occurrence, ms));
        let initial = PlaybackState {
            current: tracklist.current().map(|o| o.track),
            current_occurrence: initial_occurrence.map(|_| initial_revision),
            version: tracklist.version(),
            repeat: tracklist.repeat(),
            position: Position {
                ms: resume.map_or(0, |(_, ms)| ms),
                ..Position::default()
            },
            ..PlaybackState::default()
        };
        let inner = Arc::new(Inner {
            core: Mutex::new(Core {
                tracklist,
                player: None,
                player_id: 0,
                status: PlayerState::Stopped,
                playing: None,
                windows: VecDeque::new(),
                seq: 0,
                refill_in_flight: None,
                refill_wanted: false,
                generation: 0,
                fails: 0,
                closed: false,
                interrupted: false,
                pending_position: None,
                pending_move: None,
                last_occurrence: initial_occurrence,
                occurrence_revision: initial_revision,
                resume,
                save_published: false,
            }),
            state: watch::channel(initial).0,
            events: std::sync::Mutex::new(Some(broadcast::channel(64).0)),
            tracks,
            players,
            closing: watch::channel(false).0,
        });
        Playback { inner }
    }

    pub async fn source(&self) -> crate::SourceBuilder<Occurrence> {
        self.inner.core.lock().await.tracklist.source()
    }

    /// Ignored after close.
    pub async fn command(&self, command: Command) {
        let mut core = self.inner.core.lock().await;
        self.execute_locked(&mut core, command).await;
    }

    /// Gives the player the window again, its items read again from
    /// [`Tracks`], without changing what plays: an item's fields (its gain)
    /// may have changed. Ignored after close and when nothing plays.
    pub async fn refresh_items(&self) {
        let mut core = self.inner.core.lock().await;
        if !core.closed {
            self.inner.refresh(&mut core).await;
        }
    }

    /// Run `command` only if the tracklist is still at `expected_version` under
    /// the core lock. Returns whether the command was accepted (false if stale
    /// or closed).
    pub async fn command_at_version(&self, expected_version: u64, command: Command) -> bool {
        let mut core = self.inner.core.lock().await;
        if core.closed || core.tracklist.version() != expected_version {
            return false;
        }
        self.execute_locked(&mut core, command).await;
        true
    }

    /// Seek only if the current track occurrence revision still equals
    /// `expected_occurrence` under the core lock. Returns whether the seek was
    /// accepted.
    pub async fn seek_occurrence(&self, expected_occurrence: u64, position_ms: u64) -> bool {
        let mut core = self.inner.core.lock().await;
        if core.closed || core.sync_occurrence_revision() != Some(expected_occurrence) {
            return false;
        }
        self.execute_locked(&mut core, Command::Seek(position_ms))
            .await;
        true
    }

    async fn execute_locked(&self, core: &mut Core, command: Command) {
        let mut closing = self.inner.closing.subscribe();
        if !*closing.borrow()
            && !core.closed
            && core.player.is_none()
            && (starts_or_queues(&command)
                || (core.player_id == 0
                    && !core.tracklist.is_empty()
                    && matches!(
                        command,
                        Command::Play
                            | Command::Toggle
                            | Command::Jump { .. }
                            | Command::Next
                            | Command::Previous
                    )))
        {
            match self.inner.players.create() {
                Ok((player, events)) => {
                    core.player = Some(player);
                    core.player_id += 1;
                    let id = core.player_id;
                    tokio::spawn(follow(Arc::downgrade(&self.inner), events, id));
                    tokio::spawn(keep_position(Arc::downgrade(&self.inner), id));
                }
                Err(reason) => {
                    self.inner.emit(PlaybackEvent::Error(reason));
                }
            }
        }
        tokio::select! {
            biased;
            _ = closing.wait_for(|closed| *closed) => {},
            _ = self.inner.run(core, command) => {},
        }
        if *closing.borrow() {
            self.inner.close_core(core);
        }
        self.inner.publish(core);
    }

    /// Stops for good. Subscribers receive what was queued, then a final
    /// `Status(Stopped)` unless already stopped, then the stream ends.
    /// Returns promptly even if a command is awaiting `Tracks`.
    pub async fn close(&self) {
        // A command may hold core while awaiting Tracks. Cancel that lookup
        // before waiting for the lock; platform Player calls never block.
        self.inner.closing.send_replace(true);
        let mut core = self.inner.core.lock().await;
        self.inner.close_core(&mut core);
        self.inner.publish(&mut core);
    }

    /// The state, published on every change. Includes the position.
    pub fn state(&self) -> watch::Receiver<PlaybackState> {
        self.inner.state.subscribe()
    }

    /// What happened, for the app.
    pub fn events(&self) -> broadcast::Receiver<PlaybackEvent> {
        if let Some(events) = self
            .inner
            .events
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
        {
            events.subscribe()
        } else {
            // Closed: the stream ends at once.
            broadcast::channel(1).1
        }
    }

    /// Reads the tracklist (for the UI: entries, added, upcoming...). Its
    /// entries are [`Occurrence`]s: `.track` is the track.
    pub async fn tracklist<R>(&self, read: impl FnOnce(&Tracklist<Occurrence>) -> R) -> R {
        read(&self.inner.core.lock().await.tracklist)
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

/// Saves the position every `SAVE_POSITION_EVERY` while one player plays,
/// asleep while nothing moves, until `Playback` is gone, closes or another
/// player replaced it.
async fn keep_position(inner: Weak<Inner>, player_id: u64) {
    let Some((mut state, mut closing)) = inner
        .upgrade()
        .map(|inner| (inner.state.subscribe(), inner.closing.subscribe()))
    else {
        return;
    };
    loop {
        while !state.borrow_and_update().position.moving {
            tokio::select! {
                changed = state.changed() => if changed.is_err() { return },
                _ = closing.wait_for(|closed| *closed) => return,
            }
        }
        tokio::select! {
            _ = tokio::time::sleep(SAVE_POSITION_EVERY) => {},
            _ = closing.wait_for(|closed| *closed) => return,
        }
        let Some(inner) = inner.upgrade() else { return };
        let core = inner.core.lock().await;
        if core.closed || core.player_id != player_id || core.player.is_none() {
            return;
        }
        inner.save_position(&core);
        if let Some(error) = core.tracklist.take_error() {
            inner.emit(PlaybackEvent::Error(error));
        }
    }
}

/// Reads one player's events until its channel closes, `Playback` is
/// gone, or another player replaced it. The events waiting are handled one
/// by one, and the window is refilled once for all of them: if the app was
/// away while tracks played, it catches up and the player is not sent back
/// to a track it left.
async fn follow(
    inner: Weak<Inner>,
    mut events: mpsc::UnboundedReceiver<PlayerEvent>,
    player_id: u64,
) {
    while let Some(event) = events.recv().await {
        let Some(inner) = inner.upgrade() else { return };
        let mut core = inner.core.lock().await;
        if core.player_id != player_id {
            return;
        }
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
            inner.publish(&mut core);
            return;
        }
        inner.publish(&mut core);
    }
    // The channel closed: the player is gone. The next command that starts
    // or queues tracks makes a new one.
    if let Some(inner) = inner.upgrade() {
        let mut core = inner.core.lock().await;
        if core.player_id == player_id && !core.closed {
            core.player = None;
            inner.forget_player(&mut core);
            inner.set_interrupted(&mut core, false);
            inner.publish(&mut core);
        }
    }
}

impl Inner {
    /// Saves where the current entry is now, from the last published
    /// position: the player's own reading may lag behind a move or a seek
    /// it was just sent. Stopped, nothing is saved: a list played to its
    /// end saved 0.
    fn save_position(&self, core: &Core) {
        if core.status == PlayerState::Stopped {
            return;
        }
        let state = self.state.borrow();
        let published = state.current_occurrence == Some(core.occurrence_revision)
            && core.last_occurrence == core.tracklist.current().map(|o| o.id);
        let ms = state.position.now();
        drop(state);
        if published {
            core.tracklist.save_position(ms);
        }
    }

    fn close_core(&self, core: &mut Core) {
        if !core.closed {
            self.save_position(core);
            self.stop_player(core);
            core.player = None;
            core.closed = true;
            // The final Status first; then the stream ends for subscribers.
            self.events.lock().unwrap_or_else(|e| e.into_inner()).take();
        }
    }

    fn publish(&self, core: &mut Core) {
        let position_ms = core
            .pending_position
            .take()
            .or_else(|| core.resumed())
            .or_else(|| core.pending_move.as_ref().map(|m| m.position_ms))
            .or_else(|| core.player.as_ref().map(|player| player.position_ms()));
        let current_occurrence = core.sync_occurrence_revision();
        let new = PlaybackState {
            status: core.status,
            interrupted: core.interrupted,
            current: core.tracklist.current().map(|o| o.track),
            current_occurrence,
            version: core.tracklist.version(),
            repeat: core.tracklist.repeat(),
            position: Position {
                ms: position_ms.unwrap_or(0),
                at: Instant::now(),
                moving: core.status == PlayerState::Playing && !core.interrupted,
            },
        };
        if std::mem::take(&mut core.save_published)
            && new.status != PlayerState::Stopped
            && new.current_occurrence.is_some()
        {
            core.tracklist.save_position(new.position.ms);
        }
        if let Some(error) = core.tracklist.take_error() {
            self.emit(PlaybackEvent::Error(error));
        }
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
        // Nobody may be listening, and the stream may have ended.
        if let Some(events) = self
            .events
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
        {
            let _ = events.send(event);
        }
    }

    /// A source of new occurrences of `tracks`. The id of each is its
    /// record's, as in the app's sources, so `follow_to` finds it by id.
    fn source_of(&self, core: &Core, tracks: &[TrackId]) -> Option<Source<Occurrence>> {
        let mut source = core.tracklist.source();
        for chunk in tracks.chunks(256) {
            if *self.closing.borrow() {
                return None;
            }
            for &track in chunk {
                if let Err(error) = source.push_with(|id| Occurrence { track, id }) {
                    self.emit(PlaybackEvent::Error(format!("tracklist: {error}")));
                    return None;
                }
            }
        }
        if *self.closing.borrow() {
            return None;
        }
        source
            .finish()
            .inspect_err(|error| self.emit(PlaybackEvent::Error(format!("tracklist: {error}"))))
            .ok()
    }

    /// True if the tracklist followed the player: the window must be
    /// refilled.
    async fn on_event(&self, core: &mut Core, event: PlayerEvent) -> bool {
        if core.closed {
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
                if let Some(pending) = core.pending_move.take_if(|m| seq >= m.seq)
                    && pending.seeked
                {
                    core.pending_position = Some(pending.position_ms);
                }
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
                core.save_published |= interrupted;
                self.set_interrupted(core, interrupted);
                false
            }
            PlayerEvent::Command(command) => {
                self.run(core, command).await;
                false
            }
            PlayerEvent::Seek {
                id,
                generation,
                position_ms,
            } if generation == core.generation && core.playing == Some(id) => {
                self.run(core, Command::Seek(position_ms)).await;
                false
            }
            PlayerEvent::Seek { .. } => false,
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
        if !self.follow_to(core, &entry) {
            return false;
        }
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
        let followed = !moved || self.follow_to(core, &entry);
        if core.fails >= core.budget() {
            // Nothing plays: do not go round again.
            self.stop_player(core);
            return false;
        }
        moved && followed
    }

    /// The window ran out. If the tracklist has more, it goes on.
    async fn on_ended(&self, core: &mut Core, id: u64) {
        let Some(entry) = core.find(id) else {
            return;
        };
        if core.playing != Some(id) && !self.follow_to(core, &entry) {
            self.set_status(core, PlayerState::Stopped);
            return;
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
            // Played to its end: a restart does not go back into it.
            core.tracklist.save_position(0);
            self.set_status(core, PlayerState::Stopped);
            return;
        }
        // A paused player keeps its new window ready for `Play`.
        if intent == PlayerState::Playing
            && core.playing.is_some()
            && let Some(player) = core.player.as_mut()
        {
            player.play();
        }
    }

    /// The player went on by itself to `entry`: the tracklist is put on its
    /// occurrence, wherever it is now. The player's choice is the truth;
    /// what the user inserted meanwhile stays ahead. Returns `false` if the
    /// lookup failed so the caller does not refill from an unreconciled head.
    fn follow_to(&self, core: &mut Core, entry: &Entry) -> bool {
        if !entry.copy {
            let occurrence = entry.occurrence;
            let tracklist = &mut core.tracklist;
            match (tracklist.try_find_record(occurrence.id), tracklist.head()) {
                (Ok(Some(position)), Some(head)) if position <= head => {
                    // Behind: the list went round, or it was swapped behind.
                    // (At the head, it is there already.)
                    if position != head {
                        tracklist.jump(position);
                    }
                }
                (Ok(Some(position)), head) => {
                    let next_pos = head.map_or(0, |h| h + 1);
                    if position == next_pos {
                        tracklist.next();
                    } else {
                        tracklist.bring_next(position);
                    }
                }
                // The user removed it meanwhile: it is heard, so it is on
                // the tape again, once.
                (Ok(None), _) => tracklist.play_record(occurrence.id, occurrence),
                (Err(error), _) => {
                    self.emit(PlaybackEvent::Error(format!("tracklist: {error}")));
                    return false;
                }
            }
        }
        core.playing = Some(entry.id);
        let _ = core.sync_occurrence_revision();
        true
    }

    fn stop_player(&self, core: &mut Core) {
        if let Some(player) = core.player.as_mut() {
            player.stop();
        }
        self.forget_player(core);
    }

    /// Nothing plays, and nothing the player said is of use.
    fn forget_player(&self, core: &mut Core) {
        core.playing = None;
        core.windows.clear();
        core.refill_in_flight = None;
        core.refill_wanted = false;
        core.pending_move = None;
        core.fails = 0;
        self.set_status(core, PlayerState::Stopped);
        self.set_interrupted(core, false);
    }

    fn fresh_id(core: &mut Core) -> u64 {
        core.tracklist.fresh_id()
    }

    /// Gives the player the window of the tracklist. A track whose file is
    /// gone is forgotten and reported, and the window is built again.
    /// `refill`: the player plays `playing`, the window is around it and
    /// dropped by the player if it has moved on. Otherwise the move is
    /// explicit.
    async fn window(&self, core: &mut Core, mut refill: bool) {
        if core.player.is_none() {
            return;
        }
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
                blocking(|| core.tracklist.forget_matching(|o| o.track == track));
                self.emit(PlaybackEvent::Missing(track));
                if core.tracklist.has_error() {
                    self.stop_player(core);
                    self.set_status(core, PlayerState::Stopped);
                    return;
                }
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
                // a new generation. Another item starts from its beginning;
                // the same one is seeked to it by the caller. Either way
                // the next publish anchors at 0: the player's snapshot lags.
                core.generation += 1;
                core.windows.clear();
                core.playing = Some(current_id);
                core.pending_position = Some(0);
            }
            core.seq += 1;
            if !refill {
                core.pending_move = Some(PendingMove {
                    seq: core.seq,
                    position_ms: 0,
                    seeked: false,
                });
            }
            core.refill_wanted = false;
            core.refill_in_flight = refill.then_some(core.seq);
            core.windows.push_back((core.seq, entries));
            let Some(player) = core.player.as_mut() else {
                return;
            };
            player.set_window(Window {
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
    /// (from a stopped player, from the beginning, or from `resume` if it is
    /// still the current entry's).
    async fn start(&self, core: &mut Core, play: bool, resume: Option<(Occurrence, u64)>) {
        core.fails = 0;
        core.resume = None;
        if play && (core.playing.is_none() || core.status == PlayerState::Stopped) {
            if let Some(player) = core.player.as_mut() {
                player.stop();
            }
            core.playing = None;
        }
        let before = core.playing;
        self.window(core, false).await;
        // Checked after the window: a missing file moves the current entry.
        let resumed = resume
            .filter(|(occurrence, _)| core.tracklist.current() == Some(*occurrence))
            .map(|(_, ms)| ms);
        if core.playing.is_some() {
            if let Some(ms) = resumed {
                // Where it was stopped, or left before a restart.
                Self::seek(core, ms);
            } else if core.playing != before {
                // Another entry: from its beginning, after a restart too.
                core.tracklist.save_position(0);
            }
        }
        if play && core.playing.is_some() {
            if core.playing == before && resumed.is_none() {
                // The same entry (a jump to the head): start it over.
                Self::seek(core, 0);
                self.emit_restart(core);
            }
            if let Some(player) = core.player.as_mut() {
                player.play();
            }
            self.set_status(core, PlayerState::Playing);
        }
    }

    /// Within the current item. The next publish anchors here: the player's
    /// own snapshot may not have caught up yet.
    fn seek(core: &mut Core, position_ms: u64) {
        if let Some(player) = core.player.as_mut() {
            player.seek(position_ms);
            core.pending_position = Some(position_ms);
            if let Some(pending) = &mut core.pending_move {
                pending.position_ms = position_ms;
                pending.seeked = true;
            }
            core.tracklist.save_position(position_ms);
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

    /// `PlayNext` (`next`) or `AddToQueue`.
    async fn queue(&self, core: &mut Core, tracks: &[TrackId], next: bool) {
        blocking(|| {
            if let Some(source) = self.source_of(core, tracks) {
                core.tracklist.queue_source(source, next);
            }
        });
        self.refresh(core).await;
    }

    async fn run(&self, core: &mut Core, command: Command) {
        if core.closed {
            return;
        }
        if let Command::Seek(ms) = command
            && (core.playing.is_none() || core.status == PlayerState::Stopped)
            && let Some(current) = core.tracklist.current()
        {
            // Stopped: Play starts the current entry there.
            core.resume = Some((current, ms));
            core.tracklist.save_position(ms);
            return;
        }
        if core.player.is_none() && !edits_only(&command) {
            return;
        }
        match command {
            Command::PlaySource {
                source,
                start,
                shuffle,
            } => {
                let created = blocking(|| {
                    core.tracklist
                        .create_unless(source, start, shuffle, || *self.closing.borrow())
                        .is_some()
                });
                if created && !*self.closing.borrow() {
                    self.start(core, true, None).await;
                }
            }
            Command::QueueSource { source, next } => {
                blocking(|| core.tracklist.queue_source(source, next));
                self.refresh(core).await;
            }
            Command::PlayList {
                tracks,
                start,
                shuffle,
            } => {
                if start >= tracks.len() || *self.closing.borrow() {
                    return;
                }
                let created = blocking(|| {
                    self.source_of(core, &tracks)
                        .and_then(|source| {
                            core.tracklist
                                .create_unless(source, start, shuffle, || *self.closing.borrow())
                        })
                        .is_some()
                });
                if created && !*self.closing.borrow() {
                    self.start(core, true, None).await;
                }
            }
            Command::PlayTrack(track) => {
                let id = Self::fresh_id(core);
                core.tracklist.play_record(id, Occurrence { track, id });
                self.start(core, true, None).await;
            }
            Command::Jump { position, play } => {
                if core.tracklist.jump(position).is_some() {
                    self.start(core, play, None).await;
                }
            }
            Command::Next => {
                if core.tracklist.next().is_some() {
                    self.start(core, false, None).await;
                } else {
                    self.stop_player(core);
                }
            }
            Command::Previous => {
                // Stopped somewhere (before a restart): it counts as played.
                let resumed = core.resumed();
                core.resume = None;
                if resumed.is_some_and(|ms| ms > RESTART_AFTER_MS) {
                    self.start(core, false, None).await;
                    return;
                }
                let position = core
                    .pending_move
                    .as_ref()
                    .map(|m| m.position_ms)
                    .or_else(|| core.player.as_ref().map(|p| p.position_ms()))
                    .unwrap_or(0);
                if position > RESTART_AFTER_MS {
                    Self::seek(core, 0);
                    self.emit_restart(core);
                } else if core.tracklist.previous().is_some() {
                    self.start(core, false, None).await;
                } else {
                    Self::seek(core, 0);
                    self.emit_restart(core);
                }
            }
            Command::PlayNext(tracks) => self.queue(core, &tracks, true).await,
            Command::AddToQueue(tracks) => self.queue(core, &tracks, false).await,
            Command::Move { from, to, queued } => {
                core.tracklist.move_entry(from, to, queued);
                self.refresh(core).await;
            }
            Command::Remove(position) => {
                core.tracklist.remove(position);
                self.refresh(core).await;
            }
            Command::ClearQueue => {
                core.tracklist.clear_queue();
                self.refresh(core).await;
            }
            Command::Forget(track) => {
                blocking(|| core.tracklist.forget_matching(|o| o.track == track));
                self.refresh(core).await;
            }
            Command::SetRepeat(repeat) => {
                core.tracklist.set_repeat(repeat);
                self.refresh(core).await;
            }
            Command::Clear => {
                core.tracklist.clear_upcoming();
                self.refresh(core).await;
            }
            Command::Play => {
                if core.playing.is_some() && core.status != PlayerState::Stopped {
                    if let Some(player) = core.player.as_mut() {
                        player.play();
                    }
                    self.set_status(core, PlayerState::Playing);
                } else if core.tracklist.current().is_some() {
                    let resume = core.resume.take();
                    self.start(core, true, resume).await;
                }
            }
            Command::Pause => {
                core.save_published = true;
                if let Some(player) = core.player.as_mut() {
                    player.pause();
                }
                if core.status == PlayerState::Playing {
                    self.set_status(core, PlayerState::Paused);
                }
            }
            // Interrupted, nothing is heard: the button shows Play, and asks for it.
            Command::Toggle => {
                let next = if core.status == PlayerState::Playing && !core.interrupted {
                    Command::Pause
                } else {
                    Command::Play
                };
                Box::pin(self.run(core, next)).await;
            }
            Command::Seek(position_ms) => Self::seek(core, position_ms),
            // Play starts over; the saved position is left as it was (a
            // paused list the system stops goes on there after a restart).
            Command::Stop => self.stop_player(core),
        }
    }
}

/// Long tracklist writes (sources of a whole library) let the runtime move
/// its other tasks to another worker meanwhile. A current-thread runtime
/// has none: there they simply run.
fn blocking<R>(write: impl FnOnce() -> R) -> R {
    if tokio::runtime::Handle::try_current()
        .is_ok_and(|handle| handle.runtime_flavor() == tokio::runtime::RuntimeFlavor::MultiThread)
    {
        tokio::task::block_in_place(write)
    } else {
        write()
    }
}

mod occurrence_track {
    use serde::{Deserialize, Deserializer, Serializer};
    use tape_core::ops::TrackId;
    pub fn serialize<S: Serializer>(id: &TrackId, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&tape_core::TrackId::from(*id).0)
    }
    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<TrackId, D::Error> {
        let id = tape_core::TrackId(String::deserialize(d)?);
        TrackId::try_from(&id).map_err(serde::de::Error::custom)
    }
}

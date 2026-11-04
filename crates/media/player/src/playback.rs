//! `Playback`: the tracklist and the commands, driving the platform's
//! player (ADR 0007, sections 2 to 4).
//!
//! The player is given a window of a few items and moves through it by
//! itself. `Playback` follows what it reports and keeps the tracklist on
//! the track that plays, so the window can be moved forward.

use std::sync::{Arc, Weak};

use tape_core::ops::TrackId;
use tokio::sync::{Mutex, broadcast, mpsc, watch};

use crate::{Command, Item, Player, PlayerEvent, PlayerState, Repeat, Tracklist, Tracks};

/// How many tracks after the current one the player is given.
const NEXT: usize = 2;
/// "Previous" restarts the current track if it has played more than this.
const RESTART_AFTER_MS: u64 = 3000;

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

struct Core {
    tracklist: Tracklist<TrackId>,
    player: Box<dyn Player>,
    status: PlayerState,
    /// The player has a window (false after a stop, until one is set).
    loaded: bool,
    /// The number of the last window given to the player. Events that
    /// carry an older number come from a window since replaced.
    window: u64,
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
                loaded: false,
                window: 0,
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
/// gone. The events waiting are handled one by one, and the window is set
/// again once for all of them: if the app was away while tracks played,
/// it catches up and the player is not sent back to a track it left.
async fn follow(inner: Weak<Inner>, mut events: mpsc::UnboundedReceiver<PlayerEvent>) {
    while let Some(event) = events.recv().await {
        let Some(inner) = inner.upgrade() else { return };
        let mut core = inner.core.lock().await;
        let version = core.tracklist.version();
        let mut moved = inner.on_event(&mut core, event).await;
        while let Ok(event) = events.try_recv() {
            moved |= inner.on_event(&mut core, event).await;
        }
        if (moved || core.tracklist.version() != version) && core.loaded {
            inner.window(&mut core).await;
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

    /// True if the player moved on by itself: the window must be set again.
    async fn on_event(&self, core: &mut Core, event: PlayerEvent) -> bool {
        match event {
            PlayerEvent::Started { track, window } => {
                return window == core.window && self.on_started(core, track);
            }
            PlayerEvent::State(status) => core.status = status,
            // Stale or not, the file is broken.
            PlayerEvent::Failed { track, reason, .. } => {
                self.emit(PlaybackEvent::Failed { track, reason });
            }
            PlayerEvent::Command(command) => self.run(core, command).await,
        }
        false
    }

    /// The player plays `track`, of the latest window. If the tracklist is
    /// not there (the player went on by itself, or through the system's
    /// controls), it moves to it. Always true: the window is set again, one
    /// item further.
    fn on_started(&self, core: &mut Core, track: TrackId) -> bool {
        let tracklist = &mut core.tracklist;
        if tracklist.current() == Some(track) {
        } else if tracklist.upcoming(1).first() == Some(&track) {
            tracklist.next();
        } else if tracklist.recent(1).first() == Some(&track) {
            tracklist.previous();
        } else if let Some(index) = tracklist
            .upcoming(NEXT + 2)
            .iter()
            .position(|t| *t == track)
        {
            // Several tracks started while we were away.
            for _ in 0..=index {
                tracklist.next();
            }
        }
        if tracklist.current() == Some(track) {
            self.emit(PlaybackEvent::Started(track));
        }
        true
    }

    fn stop_player(core: &mut Core) {
        core.player.stop();
        core.loaded = false;
        core.status = PlayerState::Stopped;
    }

    /// Gives the player the window of the tracklist. A track whose file is
    /// gone is forgotten and reported, and the window is built again.
    async fn window(&self, core: &mut Core) {
        loop {
            let Some(current) = core.tracklist.current() else {
                Self::stop_player(core);
                return;
            };
            let mut tracks = core.tracklist.recent(1);
            let index = tracks.len();
            tracks.push(current);
            if core.tracklist.repeat() == Repeat::One {
                tracks.extend([current; NEXT]);
            } else {
                tracks.extend(core.tracklist.upcoming(NEXT));
            }

            let mut items: Vec<Item> = Vec::with_capacity(tracks.len());
            let mut missing = None;
            for track in tracks {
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
                core.tracklist.forget(track);
                self.emit(PlaybackEvent::Missing(track));
                continue;
            }

            core.window += 1;
            core.player.set_window(items, index, core.window);
            core.loaded = true;
            return;
        }
    }

    /// The current track changed (or must start): set the window, and
    /// play if asked. From a stopped player, from the beginning.
    /// `before` is the current track before the change: if it is still the
    /// one, an explicit play starts it over.
    async fn start(&self, core: &mut Core, play: bool, before: Option<TrackId>) {
        if play && (!core.loaded || core.status == PlayerState::Stopped) {
            core.player.stop();
            core.loaded = false;
        }
        self.window(core).await;
        if play && core.loaded {
            if before.is_some() && before == core.tracklist.current() {
                core.player.seek(0);
            }
            core.player.play();
            core.status = PlayerState::Playing;
        }
    }

    /// An edit that leaves the current track playing: only the upcoming
    /// items may change.
    async fn refresh(&self, core: &mut Core) {
        if core.loaded {
            self.window(core).await;
        }
    }

    async fn run(&self, core: &mut Core, command: Command) {
        match command {
            Command::PlayList {
                tracks,
                start,
                shuffle,
            } => {
                let before = core.tracklist.current();
                if core.tracklist.play_list(tracks, start, shuffle).is_some() {
                    self.start(core, true, before).await;
                }
            }
            Command::PlayTrack(track) => {
                let before = core.tracklist.current();
                core.tracklist.play_track(track);
                self.start(core, true, before).await;
            }
            Command::Jump(position) => {
                let before = core.tracklist.current();
                if core.tracklist.jump(position).is_some() {
                    self.start(core, true, before).await;
                }
            }
            Command::JumpAdded(index) => {
                let before = core.tracklist.current();
                if core.tracklist.jump_added(index).is_some() {
                    self.start(core, true, before).await;
                }
            }
            Command::Next => {
                if core.tracklist.next().is_some() {
                    self.start(core, false, None).await;
                } else {
                    Self::stop_player(core);
                }
            }
            Command::Previous => {
                if core.player.position_ms() > RESTART_AFTER_MS {
                    core.player.seek(0);
                } else if core.tracklist.previous().is_some() {
                    self.start(core, false, None).await;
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
                if core.loaded && core.status != PlayerState::Stopped {
                    core.player.play();
                    core.status = PlayerState::Playing;
                } else if core.tracklist.current().is_some() {
                    self.start(core, true, None).await;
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

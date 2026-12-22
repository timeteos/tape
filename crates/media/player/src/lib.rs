//! Playing music (ADR 0007): a tracklist and a player per platform.
//!
//! Two parts, as for the downloads:
//!
//! - [`Playback`], common to every platform. One per open library, for the
//!   library's whole life. It holds the tracklist, takes commands, and
//!   drives the platform's player, which it makes lazily through a
//!   [`PlayerFactory`] and again if it died. It decides what plays next;
//!   the player only plays what it is given.
//! - [`Player`], one per platform. It plays a short list of local files
//!   (the window), goes from one to the next by itself, and tells what it
//!   does through [`PlayerEvent`]s. [`SimPlayer`] is the simulated one, for
//!   tests.
//!
//! Only files on this device are played: the app gives them through
//! [`Tracks`], and a track that has no file is forgotten.
//!
//! What [`Playback`] publishes: the state (playing, paused, stopped, the
//! current track, the position) through a `watch` channel, and what
//! happened through an ordered broadcast stream. The UI shows the position
//! ([`Position::now`]); nothing polls.

#[cfg(feature = "desktop")]
pub mod desktop;
#[cfg(feature = "desktop")]
pub use desktop::DesktopPlayer;

#[cfg(feature = "uniffi")]
pub mod mobile;
#[cfg(feature = "uniffi")]
uniffi::setup_scaffolding!();

mod playback;
pub mod sim;

use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;

use tape_core::ops::TrackId;
use tokio::sync::mpsc;

pub use playback::{Occurrence, Playback, PlaybackEvent, PlaybackState, Position};
pub use sim::{SimHandle, SimPlayer, SimPlayerFactory};
pub use tape_tracklist::{Repeat, Source, SourceBuilder, Tracklist};

/// A track to play: a file of this device, present. It says everything the
/// player needs, without asking back (the title and the rest are for the
/// lock screen).
#[derive(Debug, Clone, PartialEq)]
pub struct Item {
    /// This entry of the window. Unique for the life of the [`Playback`]:
    /// two occurrences of a track (a list holding it twice, the copies
    /// under `Repeat::One`) have different ids. An entry keeps its id from
    /// one window to the next, so the player keeps it prepared. [`Tracks`]
    /// gives 0 here: [`Playback`] sets it.
    pub id: u64,
    pub track: TrackId,
    pub path: PathBuf,
    pub title: String,
    pub artist: String,
    pub album: Option<String>,
    pub cover: Option<PathBuf>,
    pub duration_ms: Option<u64>,
    /// Linear factor the player applies to this item (volume normalization,
    /// ADR 0007): 1.0 leaves the audio unchanged, and it is never above 1.0.
    pub gain: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PlayerState {
    Playing,
    Paused,
    #[default]
    Stopped,
}

/// From the platform's player to [`Playback`]. `id` is [`Item::id`];
/// `generation` is that of the latest window the player applied (a refill
/// it dropped changes nothing). An event of an older generation comes from
/// before an explicit move: [`Playback`] ignores it.
#[derive(Debug, Clone, PartialEq)]
pub enum PlayerEvent {
    /// The item `id` is heard now: it started by itself (the previous item
    /// ended), or after `set_window`, or by the system's controls.
    Started { id: u64, generation: u64 },
    /// The item `id` could not be played; the player went on with the next
    /// item of its window.
    Failed {
        id: u64,
        reason: String,
        generation: u64,
    },
    /// The item `id` ended (or failed) and the window has nothing after it:
    /// the player stops, on it.
    Ended { id: u64, generation: u64 },
    /// The player handled the window `seq`: `applied`, or (a refill whose
    /// `if_playing` did not match) dropped. Sent after [`Player::position_ms`]
    /// reflects the applied window, and before any `Started`, `Failed` or
    /// `Ended` the window causes. It lets [`Playback`] forget the windows the
    /// player no longer plays from.
    Window { seq: u64, applied: bool },
    /// From the system's media controls (lock screen, media keys, headset),
    /// and the pauses the system imposes (audio focus lost is
    /// `Command(Pause)`). [`Playback`] treats it as the app's own.
    Command(Command),
    /// A lock-screen or media-control seek targeting item `id` of `generation`.
    /// Ignored if [`Playback`] has moved to another generation or item.
    Seek {
        id: u64,
        generation: u64,
        position_ms: u64,
    },
    /// The system temporarily silences playback. User intent is unchanged.
    Interrupted(bool),
}

/// Where a [`Player`] sends what it does.
pub type PlayerEvents = mpsc::UnboundedSender<PlayerEvent>;

/// What the app, or the system's controls, ask for.
#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    // The tracklist, one to one.
    PlayList {
        tracks: Vec<TrackId>,
        start: usize,
        shuffle: Option<u64>,
    },
    PlaySource {
        source: Source<Occurrence>,
        start: usize,
        shuffle: Option<u64>,
    },
    QueueSource {
        source: Source<Occurrence>,
        next: bool,
    },
    PlayTrack(TrackId),
    PlayNext(Vec<TrackId>),
    AddToQueue(Vec<TrackId>),
    Jump {
        position: usize,
        play: bool,
    },
    /// Move a non-current entry: see `Tracklist::move_entry`.
    Move {
        from: usize,
        to: usize,
        queued: bool,
    },
    Remove(usize),
    /// Clear upcoming manually queued entries without changing playback.
    ClearQueue,
    /// Clear all upcoming entries, retaining history and the current occurrence.
    Clear,
    Forget(TrackId),
    SetRepeat(Repeat),
    // The transport.
    Play,
    Pause,
    Toggle,
    Seek(u64),
    Next,
    Previous,
    Stop,
}

/// What the player is given: a few items and where it is in them.
#[derive(Debug, Clone, PartialEq)]
pub struct Window {
    pub items: Vec<Item>,
    pub current: usize,
    /// `None`: an explicit move. `items[current]` plays now: if it is the
    /// item playing now (same id) it goes on where it is; otherwise it
    /// starts from its beginning and `Started` follows.
    ///
    /// `Some(id)`: a refill. It is applied only if the player still plays
    /// the item `id` (then `items[current].id == id` and it goes on);
    /// otherwise the whole window is dropped: the player moved on, and an
    /// event saying so is on its way. The player checks this when it
    /// applies the window, on its own thread, so nothing can slip between.
    pub if_playing: Option<u64>,
    /// Counts the explicit moves: `Playback` raises it with each one, and a
    /// refill carries the number of the move it follows. The player puts
    /// the generation of the latest window it applied in its events.
    pub generation: u64,
    /// Numbers the windows Playback sends, growing by one each. The player
    /// acknowledges each with [`PlayerEvent::Window`].
    pub seq: u64,
}

/// The platform's player. Plays a short list of local files (the window)
/// and goes from one to the next by itself, without a gap and without
/// waiting for the app. It reports what it does through the
/// [`PlayerEvents`] given when it is made, and says nothing of what it
/// was told to do (play, pause: [`Playback`] knows). It is never given the
/// whole tracklist.
///
/// Every method must return promptly: post work to the player's thread and
/// return, never wait for IO, decoding or another thread. `position_ms` reads a
/// snapshot. This lets [`Playback::close`] stop a session within the app's close
/// deadline. Desktop, Android and the simulated player follow this rule.
///
/// A new platform player, and the channel it reports on.
pub type NewPlayer = (Box<dyn Player>, mpsc::UnboundedReceiver<PlayerEvent>);

/// Makes the platform's player, and the channel it reports on. Called
/// when something is first played or queued, and again after the player
/// died. The `String` is why it could not be made, reported as a
/// [`PlaybackEvent`].
///
/// It must not call into [`Playback`]: the lock of `Playback` is held while
/// it is called, and it would deadlock.
pub trait PlayerFactory: Send + Sync {
    fn create(&self) -> Result<NewPlayer, String>;
    /// A player for listening to a track apart from playback (a duel's
    /// preview), alongside the one [`Self::create`] made. A platform whose
    /// player has system controls (the phones' lock screen and media
    /// session) makes one without them; elsewhere, one like the other.
    fn create_preview(&self) -> Result<NewPlayer, String> {
        self.create()
    }
}

/// Its methods must not call into [`Playback`]: the lock of `Playback` is
/// held while it calls them, and it would deadlock.
pub trait Player: Send {
    /// Items the player already has (same id) stay ready: opened, decoder
    /// set up. Does not change playing or paused.
    fn set_window(&mut self, window: Window);
    fn play(&mut self);
    fn pause(&mut self);
    /// Within the current item.
    fn seek(&mut self, position_ms: u64);
    /// Stops and forgets the window.
    fn stop(&mut self);
    /// Current playback position snapshot. Must already reflect an applied
    /// window before [`PlayerEvent::Window`] (`applied: true`) is emitted.
    fn position_ms(&self) -> u64;
}

/// What the app gives [`Playback`]: the item of a track, if its file is on
/// this device and present. `None`: the track cannot be played (never
/// downloaded, or missing); [`Playback`] forgets it from the tracklist and
/// reports it. The `id` of the item is ignored (`Playback` sets it).
///
/// It must not call into [`Playback`]: the lock of `Playback` is held while
/// it is awaited, and it would deadlock.
pub trait Tracks: Send + Sync {
    fn item<'a>(
        &'a self,
        track: TrackId,
    ) -> Pin<Box<dyn Future<Output = Option<Item>> + Send + 'a>>;
}

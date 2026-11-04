//! Playing music (ADR 0007): a tracklist and a player per platform.
//!
//! Two parts, as for the downloads:
//!
//! - [`Playback`], common to every platform. It holds the tracklist, takes
//!   commands, and drives the platform's player. It decides what plays
//!   next; the player only plays what it is given.
//! - [`Player`], one per platform. It plays a short list of local files
//!   (the window), goes from one to the next by itself, and tells what it
//!   does through [`PlayerEvent`]s. [`SimPlayer`] is the simulated one, for
//!   tests.
//!
//! Only files on this device are played: the app gives them through
//! [`Tracks`], and a track that has no file is forgotten.

mod playback;
pub mod sim;

use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;

use tape_core::ops::TrackId;
use tokio::sync::mpsc;

pub use playback::{Playback, PlaybackEvent, PlaybackState};
pub use sim::{SimHandle, SimPlayer};
pub use tape_tracklist::{Repeat, Tracklist};

/// A track to play: a file of this device, present. It says everything the
/// player needs, without asking back (the title and the rest are for the
/// lock screen).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    pub track: TrackId,
    pub path: PathBuf,
    pub title: String,
    pub artist: String,
    pub album: Option<String>,
    pub cover: Option<PathBuf>,
    pub duration_ms: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PlayerState {
    Playing,
    Paused,
    #[default]
    Stopped,
}

/// From the platform's player to [`Playback`].
#[derive(Debug, Clone, PartialEq)]
pub enum PlayerEvent {
    /// `track` started playing: by itself (the previous item ended), or
    /// after `set_window`, or by the system's controls. `window` is the
    /// number of the window the item belongs to: the latest the player was
    /// given when the item started.
    Started {
        track: TrackId,
        window: u64,
    },
    State(PlayerState),
    /// `track` could not be played; the player goes on with the next item.
    /// `window` as for `Started`.
    Failed {
        track: TrackId,
        reason: String,
        window: u64,
    },
    /// A command from the system's media controls (lock screen, media keys,
    /// headset). [`Playback`] treats it as the app's own.
    Command(Command),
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
    PlayTrack(TrackId),
    PlayNext(Vec<TrackId>),
    AddToQueue(Vec<TrackId>),
    Jump(usize),
    JumpAdded(usize),
    Swap(usize, usize),
    Remove(usize),
    SwapAdded(usize, usize),
    RemoveAdded(usize),
    ClearAdded,
    Clear,
    Forget(TrackId),
    SetShuffle(Option<u64>),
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

/// The platform's player. Plays a short list of local files (the window)
/// and goes from one to the next by itself, without a gap and without
/// waiting for the app. It reports what it does through the
/// [`PlayerEvents`] given when it is made. It is never given the whole
/// tracklist.
pub trait Player: Send {
    /// What to play: `items`, of which `items[current]` plays now. If
    /// `items[current]` is the track playing now, it goes on where it is;
    /// otherwise it starts from its beginning (and a `Started` event
    /// follows). Items the player already has stay ready (opened, decoder
    /// set up). Does not change playing or paused.
    ///
    /// `window` numbers the window, growing with every call. The player
    /// puts it in the `Started` and `Failed` events of the items of this
    /// window, so that [`Playback`] can tell an event caused by a window it
    /// has since replaced (quick skipping) from one that is up to date.
    fn set_window(&mut self, items: Vec<Item>, current: usize, window: u64);
    fn play(&mut self);
    fn pause(&mut self);
    /// Within the current item.
    fn seek(&mut self, position_ms: u64);
    /// Stops and forgets the window.
    fn stop(&mut self);
    fn position_ms(&self) -> u64;
}

/// What the app gives [`Playback`]: the item of a track, if its file is on
/// this device and present. `None`: the track cannot be played (never
/// downloaded, or missing); [`Playback`] forgets it from the tracklist and
/// reports it.
pub trait Tracks: Send + Sync {
    fn item<'a>(
        &'a self,
        track: TrackId,
    ) -> Pin<Box<dyn Future<Output = Option<Item>> + Send + 'a>>;
}

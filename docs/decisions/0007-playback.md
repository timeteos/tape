# 0007. Playback

- Status: Accepted; the tracklist and the common part (`tape-tracklist`,
  `tape-player` with a simulated player) are written, the platforms'
  players and the app's use of them are not
- Date: 2026-11-04

## Context

Playing music is a queue (what plays, what comes next) and a player (what
turns a file into sound). Today both are in `tape-playback`:

- `PlaybackEngine` holds a flat list of track ids and an index, resolves
  each track to its file through the catalog, and hands the platform's
  `AudioBackend` **one track at a time** (`load`, `play`, `seek`...).
- `AudioBackend` has three implementations: rodio on desktop, Media3
  (ExoPlayer) on Android through JNI, nothing real on iOS.
- The app learns that a track ended by asking the backend every 500 ms.
- A richer queue exists in `tape-core::tracklist` (history, tracks added
  to play next, the rest in order or shuffled) but nothing uses it.

One track at a time means no player can prepare the next one: skipping
waits for a file to be opened and a decoder set up, there are gaps between
tracks, and on mobile, where the system may suspend the app, the native
player has nothing to play once its one track ends. Nothing is integrated
with the system either (lock screen, media keys, headphones' buttons).

Every platform has a native player that does all this when it is given a
list of files: ExoPlayer on Android, `AVQueuePlayer` on iOS. Desktops have
no such player worth the dependency: there, a player of our own, in Rust,
does the same.

**Only files on the device are played.** A track whose file was not
downloaded (or imported) on this device cannot be played or put in the
queue: there is no streaming, and playing never downloads anything
([0005](0005-downloads.md)).

## Decision

### 1. One crate, two parts, like the downloads

`crates/media/player`, `tape-player`, replaces `tape-playback`. Like the
downloads ([0005](0005-downloads.md): `tape-transfer` and
`tape-downloader`), it has a part common to every platform and a part
that differs per platform, behind a trait:

- **The common part, `Playback`**: takes a queue and commands, and drives
  the platform's player. It decides what plays next; the player only
  plays what it is given.
- **The platform's player, `Player`**: plays a short list of local files
  (the *window*, section 3) and reports what it does. One implementation
  per platform, compiled for that platform, and a simulated one for tests.

The crate knows nothing of the catalog or the device storage: what it
needs of them is a trait the app implements (section 4), as for the
protocol crates ([0002](0002-crate-layout.md), rule 2).

### 2. The tracklist and the commands

The tracklist is a crate of its own, `tape-tracklist` (pure logic, no
files, no time, no randomness of its own), which `Playback` holds:

- A **tape** and a **head**, like a Turing machine's: the track under the
  head plays; left of it, the history, which is everything the head passed
  (tracks jumped over included); right of it, the tracks to come from the
  list the user started (an album, a tag, the library), in its order or
  shuffled. "Previous" moves the head back, "next" forward, a click in
  the tracklist moves it there.
- The tracks **added** by the user, apart from the tape: "play next" at
  their front, "add to queue" at their back. They play before the rest of
  the tape, and take their place on it (just after the head) when they do.
  The UI reads them on their own (`added()`), to show them apart.
- A list started in order puts the tracks before the one clicked behind
  the head, as if played: "previous" goes back through the album.
  Shuffled, the track clicked plays first.
- Only what was played or touched is written out; the rest of the list is
  computed position by position, and a shuffle is a permutation of indices
  (a Feistel network): a list of 100,000 tracks is neither copied nor
  shuffled in memory. For now the list's track ids are given in full
  (16 bytes a track); a source reading them from the database as needed
  can come later without changing the tracklist.

| Operation | Effect |
|---|---|
| `play_list(tracks, start, shuffle)` | the list becomes `tracks`, `tracks[start]` plays; what was ahead goes, the added tracks stay |
| `play_track(track)` | `track` plays now, written just after the head |
| `next()`, `previous()`, `jump(position)`, `jump_added(index)` | move the head (an added track jumped to: those before it are written as played) |
| `play_next(tracks)`, `add_to_queue(tracks)`, `swap_added`, `remove_added`, `clear_added` | the added tracks |
| `swap(a, b)`, `remove(position)` | the tape ahead of the head only: the history does not change |
| `forget(track)` | from everywhere (deleted, or its file gone); the head moves on if it was playing |
| `set_shuffle(seed)` | shuffles what is ahead, or puts it back in the list's order |
| `set_repeat(mode)` | `All`: after the end, back to where the list started; `One` is the player's (next still moves on) |
| `current()`, `len()`, `entries(range)`, `added()`, `upcoming(n)`, `recent(n)`, `version()` | reading; `upcoming(n)` is exactly what `n` calls to `next` return |

Commands, all from the app, map onto these, plus those of the current
track: `Play`, `Pause`, `Toggle`, `Seek(ms)`, `Stop`, and `Previous`
going back to the start of the current track if it has played more than
3 s.

What `Playback` publishes, through a `watch` channel as the downloads do:
the state (playing, paused, stopped), the current track, and the
tracklist's version (the UI reads the part it shows). The position is
read on demand (`Playback::position`), when the UI shows it: no polling
to learn that a track ended (section 3).

Everything in the tracklist is local, and nothing else enters it. The app
only gives tracks whose file is here (it filters the list it plays from).
A file that disappears after it was queued (`missing`) is found out when
the window is built: the track is forgotten and reported (section 4).

### 3. The window: what the player is given

The player is never given the whole tracklist: a shuffled library would be
100,000 items, and native players handle a few. It is given a **window**:
the previous track, the current one, and the next 2 (`upcoming(2)`; under
`Repeat::One`, the current track twice more, so the player loops it with
no special support). Each item says everything the player needs, without
asking back:

```rust
pub struct Item {
    pub track: TrackId,
    pub path: PathBuf,                // a file of this device, present
    pub title: String,                // for the lock screen and the
    pub artist: String,               // system's media controls
    pub album: Option<String>,
    pub cover: Option<PathBuf>,
    pub duration_ms: Option<u64>,
}

pub trait Player: Send {
    /// What to play: `items`, of which `items[current]` plays now. If it is
    /// the track playing now, it goes on where it is; otherwise it starts
    /// from its beginning. Items the player already has stay ready (decoder
    /// set up, buffers filled). Does not change playing or paused.
    /// `window` numbers the window, growing with every call.
    fn set_window(&mut self, items: Vec<Item>, current: usize, window: u64);
    fn play(&mut self);
    fn pause(&mut self);
    fn seek(&mut self, position_ms: u64);
    /// Stops and forgets the window.
    fn stop(&mut self);
    fn position_ms(&self) -> u64;
}
```

The player goes from one item of the window to the next **by itself**,
without waiting for the app: without a gap, and even while the app is
suspended on mobile. It tells what happened through events, sent on a
channel given when it is made (as for the downloader):

```rust
pub enum PlayerEvent {
    /// `track` started playing; `window` is the number of the window it
    /// belongs to (the latest the player was given when it started).
    Started { track: TrackId, window: u64 },
    /// The player plays, is paused, or stopped (the window ran out).
    State(PlayerState),
    /// `track` could not be played: the player goes on with the next.
    Failed { track: TrackId, reason: String, window: u64 },
    /// A command from the system: the lock screen, media keys, a headset.
    /// `Playback` treats it as the app's own.
    Command(Command),
}
```

On a `Started` of the latest window, `Playback` moves the tracklist to
that track (the next one, the previous one, or further when several
played while the app was suspended: the events wait for it) and sets the
window again, one item further. A `Started` of an older window was caused
by a window since replaced (`Next` pressed repeatedly): it moves nothing.
Numbering windows needs no state to keep in step with the player; waiting
for the events one's own commands should cause did, and got it wrong after
a stop.

Skipping fast only moves within the window, whose items are ready: each
press is instant, and each press replaces what the previous one started.
The player prepares the items ahead (opens the file, sets up the decoder,
decodes the first hundreds of milliseconds), from the local disk only.

Only the track the tracklist ends up on counts as played (`Started` sent
to the app, for listens): tracks skipped through did not play. A click on
the track playing (in a list, or in the tracklist) starts it over; `Next`
and `Previous` do not.

### 4. What the app gives `Playback`

```rust
pub trait Tracks: Send + Sync {
    /// The item of `track`, if its file is here and present; `None`
    /// otherwise, and the track is skipped.
    fn item<'a>(&'a self, track: TrackId) -> Pin<Box<dyn Future<Output = Option<Item>> + Send + 'a>>;
}
```

The app implements it with the catalog (title, artist, cover) and the
device storage (`Storage::locate`: present and there). It also listens to
`Playback`'s events to record listens as today: a listen when a track
starts, listening time as it plays.

### 5. The players

| Platform | Player | System integration |
|---|---|---|
| Android | Media3 ExoPlayer in a `MediaSessionService`, the window as its media items; reached through JNI, its Kotlin side in the Expo module | the media session: notification, lock screen, headset and Bluetooth buttons, audio focus, background playback |
| iOS | `AVQueuePlayer`, the window as its items | `AVAudioSession` (playback category, background audio), Now Playing and remote commands |
| Linux, Windows, macOS | ours: symphonia decodes, cpal plays; one thread decodes ahead into a ring buffer, the next item is opened and its decoder ready before the current one ends, so tracks follow without a gap | later: MPRIS on Linux, the system media controls on Windows and macOS |
| Tests | simulated: items "play" in a virtual time the test advances, events in order, deterministic | |

The desktop player plays FLAC, MP3, AAC and ALAC (in MP4) and WAV. Ogg
(Vorbis, Opus) is not a goal on desktop; Apple's players do not read it
either.

Like the downloaders, the mobile players are written after the desktop
one; until then the desktop player is used on every platform, in the
foreground.

## Alternatives considered

- **The whole queue to the native player.** No `Playback` to write, but a
  shuffled library is too large for it, each platform would shuffle, add
  and remove its own way, and the queue would be written four times.
- **One track at a time** (today). Simple, but no preparation of the next
  track, gaps, and nothing to play when a mobile app is suspended.
- **Our own player everywhere**, mobile included. One player to write, the
  same formats everywhere; but no hardware decoding (battery), and the
  system integration, the hardest part on mobile, is to be written anyway.
- **A cross-platform library** (rodio, which the desktop uses today). It
  plays one source after another but gives no control over preparing the
  next one, and its seeking and position are approximate. symphonia and
  cpal, which it is built on, are kept; rodio goes.
- **Polling the player** (today, every 500 ms). Events say when a track
  starts or ends; only the position is read, when shown.

## Open questions

- **Ogg at import**: the desktop and Apple players do not play it; only
  Android does. Import keeps accepting it, or refuses it?
- **Repeat** (the queue again, one track again): not in this decision.
- **The tracklist across restarts**: lost when the app stops, for now.
- **The window's size**: 1 previous and 2 next to start with; to be
  measured.
- **Crossfade**: possible in the desktop player, not planned.

## Consequences

- `tape-playback` is replaced by `tape-player`; `tape-core::tracklist`
  became `tape-tracklist`. rodio leaves the workspace; symphonia and cpal
  come in.
- The app's controllers send commands and read `Playback`'s state; they
  no longer resolve tracks or poll the player. The play buttons are only
  offered on tracks whose file is here.
- The Android code in `tape-mobile-bridge` (one track at a time over JNI)
  is replaced by a window over JNI and a `MediaSessionService`.
- Tests: `Playback` against the simulated player (a queue played to its
  end, `Next` pressed faster than tracks start, the system's commands,
  a file gone missing, events caught up after a suspension, shuffle);
  the desktop player on the fixtures of `tape-import` (tracks follow each
  other without a gap, seeking, a damaged file reported and skipped).

# 0007. Playback

- Status: Accepted; desktop, Android and iOS players implemented.
  Written: the tracklist (`tape-tracklist`), the common
  part (`tape-player` with a simulated player), the desktop, Android and iOS
  players, and the app's use of them.
- Date: 2026-11-04

## Context

Playing music is a queue (what plays, what comes next) and a player (what
turns a file into sound). Before this decision both were in `tape-playback`
(now deleted):

- `PlaybackEngine` held a flat list of track ids and an index, resolves
  each track to its file through the catalog, and handed the platform's
  `AudioBackend` **one track at a time** (`load`, `play`, `seek`...).
- `AudioBackend` had three implementations: rodio on desktop, Media3
  (ExoPlayer) on Android, nothing real on iOS.
- The app learned that a track ended by asking the backend every 500 ms.
- A richer queue existed in `tape-core::tracklist` (history, tracks added
  to play next, the rest in order or shuffled) but nothing used it.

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

One `Playback` per open library, for the library's whole life. It holds
a `PlayerFactory` and makes the platform's player on the first command
that starts or queues tracks, and again if it died; a transport command
with no live player does nothing. A creation that fails is reported as an
event, not returned.

What `Playback` publishes, through a `watch` channel as the downloads do:
the state (playing, paused, stopped), the current track, the tracklist's
version (the UI reads the part it shows), and the position (`Position`:
what it was, when, and whether it moves), read from the player on every
publish, or anchored at the target of an explicit move. The UI shows it
(`Position::now`); nothing polls to learn that a track ended (section 3).

Everything in the tracklist is local, and nothing else enters it. The app
only gives tracks whose file is here (it filters the list it plays from).
A file that disappears after it was queued (`missing`) is found out when
the window is built: the track is forgotten and reported (section 4).

### 3. The window: what the player is given

The player is never given the whole tracklist: a shuffled library would be
100,000 items, and native players handle a few. It is given a **window**:
the previous track, the current one, and the next 2 (`upcoming(2)`; under
`Repeat::One`, the current track twice more, so the player loops it with
no special support). It goes from one item to the next **by itself**:
without a gap, and even while the app is suspended on mobile.

```rust
pub struct Item {
    pub id: u64,                      // this entry of the window (below)
    pub track: TrackId,
    pub path: PathBuf,                // a file of this device, present
    pub title: String,                // for the lock screen and the
    pub artist: String,               // system's media controls
    pub album: Option<String>,
    pub cover: Option<PathBuf>,
    pub duration_ms: Option<u64>,
}

pub struct Window {
    pub items: Vec<Item>,
    pub current: usize,
    pub if_playing: Option<u64>,
    pub generation: u64,
    pub seq: u64,                     // every window, explicit or refill
}

pub trait Player: Send {
    fn set_window(&mut self, window: Window);
    fn play(&mut self);
    fn pause(&mut self);
    fn seek(&mut self, position_ms: u64);
    fn stop(&mut self);               // stops and forgets the window
    fn position_ms(&self) -> u64;
}

pub enum PlayerEvent {
    Started { id: u64, generation: u64 },   // the item is heard now
    Failed { id: u64, reason: String, generation: u64 },  // it went on
    Ended { id: u64, generation: u64 },     // nothing after it: stopped
    Window { seq: u64, applied: bool },     // a window handled: applied,
                                            // or a refill dropped
    Command(Command),                 // system controls and permanent pauses
    Interrupted(bool),                // temporary system silence; intent unchanged
}
```

The player and `Playback` work at the same time: while `Playback` reads
the catalog to fill the window, the player may move on; while the player
starts an item, the user may press "next" again. Three things keep them in
step without either waiting for the other, and without state to keep in
step:

- **Every entry of the tracklist is an occurrence with an id.**
  `Playback` holds a `Tracklist<Occurrence>` (a track and an id from its
  counter): a list started gives each of its tracks a fresh occurrence, so
  do the tracks added and played. Two occurrences of a track (a list
  holding it twice) are two entries; an occurrence keeps its id whatever
  the edits (swaps, removals, shuffles). The window's items carry those
  ids (the copies under `Repeat::One`, which are not entries of the
  tracklist, get ids of their own), so the player keeps prepared what it
  already has.
- **The tracklist follows what is heard, exactly.** When the player says
  it started an entry, `Playback` finds that occurrence in the tracklist
  (`Tracklist::find`, no limit) and moves there: to the next position if
  it is next; if an edit moved it meanwhile, it is taken out of what is
  ahead (or of the added tracks) and played under the head, so that what
  the user inserted stays ahead; behind the head (a list going round
  under `Repeat::All`), the head goes back to it; gone (removed meanwhile),
  it is played under the head, once. A copy under `Repeat::One` leaves the
  tracklist where it is. The player's choice is never corrected: what
  played is what the tracklist says played. Nothing is guessed, so
  nothing is bounded by a search depth or a count of windows remembered.
- **A refill is conditional**: a window that only changes what is around
  the current entry (after an edit, or after the player moved on) says
  `if_playing: Some(id)`, and the player applies it only if it still plays
  that entry, checked on its own thread when it applies it. Otherwise it
  drops the window: it has moved on, and the event saying so is on its
  way, after which `Playback` fills the window again. An explicit move
  ("next", a click) says `None` and always applies: if the entry is the
  one playing it goes on, otherwise it starts from its beginning.
- **The player acknowledges every window** (`Window { seq, applied }`),
  before any event the window causes. `Playback` keeps only the window the
  player has and those still on their way to it, to know what the ids it
  may report stand for. At most one refill is on its way at a time:
  edits made meanwhile are gathered into one refill sent when the player
  answers. So what is kept is bounded (the window the player has, one
  refill, and explicit moves in flight), however long the session,
  whatever the edits, even with a player that stopped answering. A player
  that dies closes its channel: playback stops, and the next command that
  starts or queues tracks makes a new player.
- **Explicit moves are numbered** (`generation`); a refill carries the
  number of the move it follows, and the player tags its events with the
  number of the latest window it applied. An event of an older number
  comes from before a move the user made since ("next" pressed several
  times): it moves nothing.

`PlaybackState.interrupted` reports temporary system silence separately from
`status`, which remains the user's playing/paused/stopped intent. The player
sends `Interrupted(true)` on transient audio focus loss and `Interrupted(false)`
when it ends. These are engine-wide events, independent of window generations.
Android keeps `playWhenReady` unchanged so ExoPlayer resumes when focus returns.
A user Pause during the interruption clears it and prevents that resumption.
Permanent focus loss and becoming noisy still send `Command(Pause)`. Stop
clears `interrupted` in Playback and resets Android's interruption bookkeeping.
A stopped session does not leave the UI marked interrupted.

Accounting uses one ordered `Playback::events()` broadcast stream:

```rust
pub enum PlaybackEvent {
    Started { track: TrackId, duration_ms: Option<u64> },
    Status(PlayerState),
    Interrupted(bool),
    Missing(TrackId),
    Failed { track: TrackId, reason: String },
    Error(String),
}
```

`Status` and `Interrupted` are emitted on each change, in the same stream as
`Started`. The duration comes from the window's Item, including explicit
restarts, so the app needs no catalog query to begin accounting. The watch
state remains for the UI; its coalescing cannot hide accounting transitions.
The app stamps each received event immediately, with no intervening await,
and updates heard time without catalog I/O. Writes go through an mpsc
queue to a separate writer task. A blocked catalog writer therefore
cannot hide a complete interruption or delay a start's timestamp.
Problems (`Missing`, `Failed`, `Error`) write nothing; a task of its own
subscribes to the events and shows them.
Interrupted time is excluded and the current play survives the interruption.
On broadcast lag, the reader ends the old play at the timestamp of its last
read event and flushes that known heard time. It ignores all subsequent events
until Started; Pause/Play cannot revive the old track after a lost start.
At that Started only, it reads `states.borrow()` to resynchronize both intent
and interruption before beginning the new play. Later Status/Interrupted
messages apply idempotently as usual. Outside recovery, Started never implies
Playing: accounting uses the last Status it read.

A normal library close or app quit closes `Playback`, which ends the
event stream for the accounting reader after a final `Status(Stopped)`,
then drains accounting's queued writes while the catalog is open, before
session tasks are aborted or the runtime is shut down. The desktop quit
hook calls this explicitly; dropping the app also performs it. Each session
runs shutdown once: concurrent callers wait for that same drain-then-abort
completion. Closing is permanent: later commands, from retained clones or
late system controls, are ignored. One close deadline (3 s) covers close
and drain. A command stuck in a catalog lookup does not hold close:
`Playback` cancels the lookup it was waiting on and ignores every later
command, so the stuck command plays nothing when it resumes. This relies on
`Player` methods never blocking (they post and return). Quitting while a
replaced library is still draining waits for it too, within the same
deadline, and no library is opened after quit begins. A timeout is logged
before the remaining tasks are aborted. A cancelled writer completion is
logged as failure. A process kill still loses heard time
not written yet ([0001](0001-operation-log-and-replication.md), `RecordListen`).

The player reports what happens to the items and nothing of what it was
told: whether it plays or is paused is what the app and the system asked
for, so a late report never overwrites a newer command. When the window
runs out (`Ended`) while the tracklist has more, `Playback` goes on with
it (the window came too late, or its items failed), playing or paused as
it was. Failures are counted as they come: files that all fail one after
the other stop it after one round (one failure under `Repeat::One`),
instead of looping.

Skipping fast only moves within the window, whose entries are ready: each
press is instant. The player prepares the entries ahead (opens the file,
sets up the decoder), from the local disk only.

Only the track the tracklist ends up on counts as played (`Started` sent
to the app, for listens): tracks skipped through did not play. A click on
the track playing (in a list, or in the tracklist) starts it over; "next"
and "previous" do not. Neither the player nor the app's `Tracks` may call
into `Playback` from inside a call it makes to them (it holds its lock).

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
`Playback`'s ordered events to record listens; what counts as a listen
is specified with the operations that record it
([0001](0001-operation-log-and-replication.md), `RecordListen`).

### 5. The players

| Platform | Player | System integration |
|---|---|---|
| Android | Media3 ExoPlayer in a `MediaSessionService`, the window as its media items; reached through UniFFI, its Kotlin side in `crates/media/player/android/` ([0002](0002-crate-layout.md), rule 9) | the media session: notification, lock screen, headset and Bluetooth buttons, audio focus, background playback |
| iOS | `AVQueuePlayer`, the window as its items | `AVAudioSession` (playback category, background audio), Now Playing and remote commands |
| Linux, Windows, macOS | ours: symphonia decodes, cpal plays; one thread decodes ahead into a ring buffer, the next item is opened and its decoder ready before the current one ends, so tracks follow without a gap | later: MPRIS on Linux, the system media controls on Windows and macOS |
| Tests | simulated: items "play" in a virtual time the test advances, events in order, deterministic | |

The desktop player plays FLAC, MP3, AAC and ALAC (in MP4) and WAV. Ogg
(Vorbis, Opus) is not a goal on desktop; Apple's players do not read it
either.

The Android player is implemented in `crates/media/player/android/` and
`src/mobile.rs`. Its Expo module is autolinked by the mobile app. The bridge
installs the `PlayerHost` foreign trait before opening Rust; its `PlayerFactory`
creates a `NativePlayer`. All scaffolding is in `libtape_mobile.so`.
The iOS host lives in `crates/media/player/ios/`, uses AVQueuePlayer and
MPRemoteCommandCenter, and is installed before opening the mobile Rust app.

Rust posts typed windows and transport operations to the application looper
without waiting. Occurrence ids, window sequence numbers and generations
cross as full-width unsigned integers. A pure playlist diff inserts, removes and moves media
items without removing retained occurrences. Conditional windows are checked
on that looper and acknowledged before playlist listeners can report events.
Window application is a transaction: item events are suppressed throughout
incremental edits and reconciled only after the final selection is installed.
Removing the old last item cannot produce an intermediate `Ended`. Windows
never change `playWhenReady` or call pause/play. On replacement, the final
occurrence is inserted if needed and selected by seek before the old one is
removed; retained occurrences then stay in the incremental playlist diff.
This preserves transient focus suppression. Only a Play command from Playback
may make a fresh play/focus request; refills and replacements wait for the
other focus owner to release focus. A preparation failure while paused stays attached to that occurrence without moving the
tracklist. On Play it reports `Failed` with the latest applied generation and
moves on, or ends the window. Replacing the occurrence drops its pending failure.

`Started` follows Media3's playing state and media-item transitions; `Ended`
marks the end of the window. A failed item is reported and the next item is
prepared, or the window ends. Repeat and shuffle are disabled. The media
source uses `FileDataSource`, so even a malformed window cannot stream.

A `ForwardingSimpleBasePlayer` exposes an explicit, consistent command list
and converts session transport operations into Rust commands; the tracklist owns
moves and seeks. Next and Previous are always advertised. Controllers cannot
prepare, edit playlists, set repeat/shuffle, or seek to an indexed media item.
Seeks within the current item normalize negative and unset positions to zero
before the UniFFI call. Permanent audio focus loss and becoming noisy report Pause commands;
transient focus suppression reports `Interrupted` on and off. Item metadata
includes title, artist, album, artwork URI and
duration. A main-looper timer publishes an immutable position snapshot every
100 ms and on playback changes. The UniFFI host reads and extrapolates that snapshot
without posting to the main thread.

The process owns the engine (ExoPlayer and its MediaSession). Destroying the
hosting service detaches the session without releasing the engine or closing
its event channel, so the tracklist survives a task swipe while paused. Play
starts the service again and re-adds the same session if hosting stopped. This
uses `startService` for user-initiated playback with the app in the foreground;
background starts are not handled. An exception or explicit release from Rust
releases the engine and closes its event channel; the app can create a new
player after an exception. Kotlin callbacks only send channel events.

## Alternatives considered

- **The whole queue to the native player.** No `Playback` to write, but a
  shuffled library is too large for it, each platform would shuffle, add
  and remove its own way, and the queue would be written four times.
- **One track at a time** (the old engine). Simple, but no preparation of the next
  track, gaps, and nothing to play when a mobile app is suspended.
- **Our own player everywhere**, mobile included. One player to write, the
  same formats everywhere; but no hardware decoding (battery), and the
  system integration, the hardest part on mobile, is to be written anyway.
- **A cross-platform library** (rodio, which the desktop used). It
  plays one source after another but gives no control over preparing the
  next one, and its seeking and position are approximate. symphonia and
  cpal, which it is built on, are kept; rodio goes.
- **Polling the player** (the old engine, every 500 ms). Events say when a track
  starts or ends; the position travels with the state, with when it was true.

## Open questions

- **Ogg at import**: the desktop and Apple players do not play it; only
  Android does. Import keeps accepting it, or refuses it?
- **Repeat** (the queue again, one track again): not in this decision.
- **The tracklist across process restarts**: lost when the process dies, for now.
  Media-button receivers and `onPlaybackResumption` are out of scope: resuming
  after process death requires persisting and restoring the tracklist first.
- **The window's size**: 1 previous and 2 next to start with; to be
  measured.
- **Crossfade**: possible in the desktop player, not planned.

## Consequences

- `tape-playback` is replaced by `tape-player`; `tape-core::tracklist`
  became `tape-tracklist`. rodio and `tape-playback` left the workspace; symphonia and cpal
  come in.
- The app's playback commands (run one after the other by the playback
  worker of the library session) send commands to `Playback`; they
  no longer resolve tracks or poll the player for track changes. One task
  publishes the player and tracklist views from the state (the position
  anchored in it); another reads the events for accounting. The play
  buttons are only offered on tracks whose file is here.
- The Android window player and its MediaSessionService live together in
  `crates/media/player/`, with typed UniFFI transport in `src/mobile.rs`.
- Tests: `Playback` against the simulated player (a queue played to its
  end, `Next` pressed faster than tracks start, the system's commands,
  a file gone missing, events caught up after a suspension, shuffle);
  the desktop player on the fixtures of `tape-import` (tracks follow each
  other without a gap, seeking, a damaged file reported and skipped).

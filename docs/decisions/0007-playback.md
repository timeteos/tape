# 0007. Playback

- Status: Accepted; desktop, Android and iOS players implemented.
  Written: the tracklist (`tape-tracklist`), the common
  part (`tape-player` with a simulated player), the desktop, Android and iOS
  players, and the app's use of them. Database-backed tracklists, restart
  restoration, replacement confirmation on desktop and mobile, and desktop
  paging/moves across components are implemented, and the mobile Now playing
  screen shows the tracklist as its second page (paged, with move and remove).
  Native confirmation UI
  has not been validated on devices.
- Date: 2026-11-04
- Revised: 2026-12-06 (volume normalization)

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

The tracklist is a crate of its own, `tape-tracklist`, which `Playback`
holds. It owns navigation and editing rules; the app connects it to database
storage without giving the tracklist or player a dependency on the catalog
([0002](0002-crate-layout.md)).

- A **unified tape** `L`, a **head** (`head`), and a **queue pointer**
  (`queue_end`):
  - History: `L[0..head]`
  - Current: `L[head]`
  - Queue: `L[head + 1..queue_end]` (empty when `queue_end <= head + 1`)
  - Next up: `L[queue_end.max(head + 1)..len]`
- Tracks **manually queued** by the user live directly on `L`: `PlayNext`
  inserts a source immediately after `head` and advances `queue_end`;
  `AddToQueue` inserts one at `queue_end.max(head + 1)` and advances
  `queue_end`. Each source keeps its internal canonical order. Because
  manually queued entries stay in place on `L` rather than migrating
  between two separate lanes, `Previous` and `Next` are exact inverses
  (for example, listening to `X` with queued `A, B` and later `C`: moving
  to `A`, hitting `Previous` to `X`, and hitting `Next` returns to `A`,
  then `B`, then `C`). If the user steps `Previous` past `X` to an earlier
  track `W` while `queue_end` lies ahead, `X` sits inside `L[head + 1..queue_end]`
  so the UI's Queue-then-Next-up display still matches exact playback order.
- **Hard invariant — navigation never reorders the tracklist**: `Previous`,
  `Next`, and clicking any track on the tracklist (`jump(position)`) move
  only `head` and must never change the order of the tracklist. Jumping
  past Queue entries leaves them in place in history before the new head,
  just like any other skipped track, and normalizes `queue_end` to `0` once
  the Queue is drained or passed so later backward navigation or `Repeat::All`
  wraps never resurrect earlier tracks into Queue. Clicking inside the
  tracklist requires no replacement confirmation. The sole sanctioned
  reorder on advance is `bring_next(position)`, used by `Playback::follow_to`
  when the native player has already advanced to a prepared item past a
  concurrent insertion so what the user inserted stays ahead (section 3).
- **Random order at creation**: `Order::Random` materializes a seeded
  Feistel permutation into `sequence` when the tracklist is created.
- **Repeat controls**: `Repeat` (`Off`, `All`, `One`) is carried in
  `TracklistViewModel` and toggled from the desktop player bar and the
  mobile Now Playing controls.
- Moves (`move_entry(from, to, queued)`) take any non-current entry to any
  place: into history before the current entry, or after it into the Queue
  (`queued`, which may start a Queue) or Next up. The current entry cannot be
  moved. Occurrence identity follows the entry through a move; a move in
  place with the other `queued` crosses the Queue / Next up boundary.

The tracklist operations are:

| Operation | Effect |
|---|---|
| `create(source, start, seed)` | Replace the tracklist with a frozen source (canonical or seeded Feistel random order); `queue_end = 0` |
| `play_track(track)` | Insert immediately after `head` and move `head` to it, keeping pending Queue entries right after |
| `play_next` / `add_to_queue` / `queue_source` | Insert at `head + 1` or `queue_end.max(head + 1)` and advance `queue_end` |
| `next()`, `previous()`, `jump(position)` | Move only `head` along `L`; never change tracklist order |
| `bring_next(position)` | Move an upcoming entry to `head + 1` and make it current (native player catch-up on concurrent edits) |
| `move_entry(from, to, queued)` | Move a non-current entry to `to` (counted after the move), into history, the Queue (`queued`) or Next up; `head` and `queue_end` follow |
| `remove(position)` | Remove any non-current entry (`position != head`) |
| `clear_queue()` | Remove `L[head + 1..queue_end]`; keep history, current and Next up |
| `clear_upcoming()` (UI Clear) | Remove all upcoming entries (`L[head + 1..]`); keep history, current occurrence and playback position |
| `clear()` | Empty all stored entries; used for a complete reset |
| `forget(track)` | Remove unavailable occurrences, including history; move on if the current entry is removed |
| `set_repeat(repeat)` | Set `Repeat::Off`, `Repeat::All` or `Repeat::One` |
| `read_history(range)`, `read_queue(range)`, `read_upcoming(range)`, `read(range)` | Bounded range reads over each section or the unified tape |

#### UI intent and replacement

The UI sends intent, without reconstructing view state:

```rust
Play(Order) // Canonic | Random | StartingAt(track_id)
PlayTrackNow(track_id)
PlayNext(QueueSource) // Track | Album | Tag
AddToQueue(QueueSource)
```

The app captures its current view's complete ordered query when it handles
`Play`, before queueing work. Navigating to another view afterward does not
change that request. Visible row ranges do not restrict playback.
A plain click on a local catalog track, on the desktop or on the phone, sends
`PlayTrackNow(track_id)`. This inserts it immediately after the tape head
(or at the start of an empty tape) and plays it: "play next", then "next".
The added queue is preserved and no replacement prompt opens. The desktop
track menu’s Play action uses `StartingAt(track_id)`, always in canonical order.
Play and Random buttons send `Canonic` and `Random`, respectively. Queue
sources are independent of the current view; artists are not queue sources.

A `Play` request replaces the whole tracklist, including its history and
added entries. If entries remain to play after the current one (upcoming
tape or added entries), the app first asks whether to erase the tracklist.
Before confirmation, the request changes neither playback nor the stored
tracklist; ongoing playback can continue. Cancellation changes nothing. Confirmation applies the captured request,
not the view open when the user answers. Clearing and creating the new
tracklist form one database transaction.

For this replacement check, “empty” means nothing remains to play after
the current entry. A tracklist containing only history needs no confirmation;
it is erased when the new source starts. This check is separate from
navigation within the tracklist and from adding to its queue. Queue commands
do not create a tracklist on their own; an invalid request is dropped and
logged.

Creation follows the requested order:

| Order | Initial state |
|---|---|
| `Canonic` | Empty history, first source track current, next 50 available as the logical upcoming window |
| `Random` | Empty history, current and upcoming entries follow a seeded Feistel permutation of the whole source |
| `StartingAt(track_id)` | Canonical order; the prefix before the clicked track is navigable history, the clicked track is current, the next 50 form the upcoming window |

The canonical prefix is history for navigation, not evidence that those
tracks were heard. Listen accounting still depends on playback events.

#### Database storage and restart persistence

**The tracklist is persisted in the database.** It is device-local state,
scoped to a library, and is not a replicated catalog operation or a read
model rebuilt from the operation log. Closing the library or the process
must not erase it. Reopening restores the saved logical tracklist without
rerunning its source queries.

Persist enough to reconstruct the same tracklist: frozen source records,
the unified materialized sequence ordering, edits, `head`, `queue_end`,
occurrence identities, and repeat mode. Duplicate tracks remain distinct
occurrences. Restoring or reading another page must not assign new
identities to existing entries. Persist each structural edit atomically
so a restart does not duplicate or lose an entry partway through an
operation.
UI Clear removes pending entries from the saved tracklist, retaining history
and the current occurrence. It neither stops nor restarts the native player:
a conditional window refill preserves the playing item and its position.
Clearing only the added queue also leaves the current track untouched.
Replacement removes the old tracklist and stores the new one atomically.

Database storage is required for **all three components**: history,
upcoming tape and added entries. An album or especially a tag added with
`PlayNext` or `AddToQueue` can be as large as the library. It must not be
resolved into an unbounded in-memory queue. Disk use may grow with the
library, retained history and edits; resident memory must stay bounded.
Source construction, database reads, metadata reads and UI views use bounded
batches or pages. Neither advancing through a source nor recording edits
may accumulate an unbounded collection in RAM.

Sources are frozen when created, including sources added to the queue.
Store their IDs in canonical order on disk with indexed ordinal access,
building the snapshot from a consistent query result in bounded batches.
Imports, tag changes and other catalog changes do not refresh an existing
source. Deleted tracks are skipped. Source storage must retain its ordering
when a referenced track is deleted, rather than renumbering the source and
changing the shuffle.

Canonical position `p` resolves source ordinal `p`; random position `p`
resolves `Feistel(seed, source_length, p)`. The permutation is computed
position by position, never by shuffling a full in-memory list. Persisting
the seed and the frozen source preserves the order across restarts. An
indexed ordinal lookup resolves each requested track; deep SQL offsets are
not the random-access mechanism. `StartingAt` locates the clicked track's
ordinal without loading its prefix into memory.

Keep the tracklist's navigation and editing capabilities, including moves
across history, Queue and Next up. Reads must support bounded ranges over
the unified tape without loading the full sequence into RAM; both desktop
and mobile tracklists use infinite scroll over the full virtualized list
rather than manual page buttons.
Rust reads use `read(range)`, `read_history(range)`, `read_queue(range)`
and `read_upcoming(range)`; track values support serde for storage. The
database is `tracklist.db` alongside this device's library catalog. Its
`records` table holds frozen source values and ordinals, `sequence` holds
unified tape positions `(pos, record)`, and `state` holds `head`,
`queue_end`, `len`, `repeat` and scalar metadata. Positions are explicit on
disk in this first implementation; edits may shift a suffix.

Restoration starts stopped; audio starts on an explicit user action. The
position in the current entry is saved in `state` with that entry, outside
the edits, for a phone's system can end a paused app without warning: on
pause, seek, interruption and close, and every 10 s while playing against a
kill mid-track. It is the published position, as the UI shows it: the
player's own reading lags behind a move or a seek just sent. Play on the
restored entry seeks to it; any other start begins at 0, and a move to
another entry saves 0. System media-button resumption after process death remains open
below. Native player
windows are rebuilt from the restored tracklist.

Transport commands retain their own rules: Play, Pause, Toggle, Seek, Stop,
and Previous restarting the current track after more than 3 seconds. They
do not trigger source-replacement confirmation. `upcoming(n)` remains exactly
what `n` calls to Next would return; Repeat All returns to the source's start,
and Repeat One is handled by the player while explicit Next still moves on.

One `Playback` per open library, for the library's whole life. It holds
a `PlayerFactory` and makes the platform's player on the first command
that starts or queues tracks, and again if it died; a transport command
with no live player does nothing, but a seek moves where Play starts. A
creation that fails is reported as an event, not returned.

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
  the edits (moves, removals, shuffles). The window's items carry those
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
read event (writing a listen if its known heard time reached the threshold). It ignores all subsequent events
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
logged as failure. A process kill still loses any play in memory
([0001](0001-operation-log-and-replication.md), `RecordPlay`).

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
the current entry inside the tracklist starts it over. Catalog row
clicks use `PlayTrackNow` as described in section 2. "Next" and "previous"
do not restart the current entry merely by landing on it.
Neither the player nor the app's `Tracks` may call into `Playback` from inside
a call it makes to them (it holds its lock).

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
([0001](0001-operation-log-and-replication.md), `RecordPlay`).

### 5. The players

| Platform | Player | System integration |
|---|---|---|
| Android | Media3 ExoPlayer in a `MediaSessionService`, the window as its media items; reached through UniFFI, its Kotlin side in `crates/media/player/android/` ([0002](0002-crate-layout.md), rule 9) | the media session: notification, lock screen, headset and Bluetooth buttons, audio focus, background playback |
| iOS | `AVQueuePlayer`, the window as its items | `AVAudioSession` (playback category, background audio), Now Playing and remote commands |
| Linux, Windows, macOS | ours: symphonia decodes, cpal plays; one thread decodes ahead into a ring buffer, the next item is opened and its decoder ready before the current one ends, so tracks follow without a gap | the desktop app's media controls: MPRIS on Linux, Now Playing and remote commands (`MPNowPlayingInfoCenter`, `MPRemoteCommandCenter`) on macOS, from the player and queue views; Windows is planned |
| Tests | simulated: items "play" in a virtual time the test advances, events in order, deterministic | |

The desktop player plays FLAC, MP3, AAC and ALAC (in MP4) and WAV. The
import refuses Ogg and Opus ([0006](0006-importing-files.md)).

**Output device.** The desktop player plays to this computer's default output
or, when speakers are selected, to every selected AirPlay speaker together,
each with its own volume. The choice belongs to the session and is not saved.
Changing the speakers moves the stream and keeps the position; losing every
selected speaker pauses, as for a lost device. Discovery updates a selected
speaker found again at another address, which moves the stream. Tape sends AirPlay 1 (RAOP)
itself, to speakers that take unencrypted, uncompressed ALAC: sound servers'
RAOP sinks have no flush (a pause is heard seconds late), no groups and were
silent on HomePods. macOS uses the same sender: its public API cannot send
one app's own decoded audio to chosen AirPlay speakers. CoreAudio lists no
AirPlay device for an app to choose; AirPlay is reached as the system output.
`AVSampleBufferAudioRenderer` plays only to a CoreAudio device.
`AVRoutePickerView` routes only an `AVPlayer` or the whole system, through
Apple's picker, and `AVOutputContext` is private. Packets are sent 500 ms
before they play, so the shown
position and the `Started` events follow what is heard (a packet publishes its
position once its last sample has played), and a pause is a `FLUSH` that drops
what was sent and not heard; the engine then rewinds to the heard position.
RTSP requests run on one control thread per receiver, never on the pacing
thread, so a receiver that stops answering cannot delay the others' audio; a
failed request drops it from the group. A
tracklist edit that replaces the next track within the last 500 ms of the
current one lets up to 500 ms of the old next track play.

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

### 6. Volume normalization

Albums mastered loud and quiet play at about the same loudness. The device
setting `volume_normalization` ([0013](0013-device-settings.md)) is on by default.

**The loudness is a field of the track.** `Loudness` is the integrated loudness
(EBU R128 / ITU BS.1770) in hundredths of LUFS, an `i16`, from −70 to +10 LUFS:
outside it is not a loudness (below −70 is the absolute gate, silence; above +10
is not real audio). It is the track field `Loudness`
([0001](0001-operation-log-and-replication.md)): replicated like the others, last
writer wins, and `None` ("measured, and there is none") is a clear, so nothing
measures it again. A track whose `loudness_v` is empty is not measured yet; a
measure only fills those, so it never overwrites another device's. It is the
app's, never a user's: the metadata editor refuses it, and Library care, lookup
and search ignore it. Replication and the views take no notice of
it: the catalog announces each commit with its operations, and the sync and the
player skip the loudness ones, so they wake no early sync and refresh nothing.
Two sources:

- **Tags, at import.** `prepare` ([0006](0006-importing-files.md)) never decodes.
  It reads the source's ReplayGain track gain (loudness = −18 − gain), and the
  track is registered with it (`NewTrack::loudness`). Without a tag, the track
  is left to measure. An export writes the gain back ([0006](0006-importing-files.md)),
  so a library exported and imported again is not measured twice.
- **Measuring, on the desktop.** A background task of the library session, only
  on a device with an importer (the phone has none and receives the field by
  sync), decodes the files of this device whose track is not measured yet and
  feeds `ebur128` (symphonia decoding, planar samples). A pass runs when the
  library opens, and when nothing is left to import or download after files
  arrived ([0005](0005-downloads.md), "Arrivals"): tracks show and play first,
  and are measured after. It goes through the tracks by
  batches of 64 keyed by track id, on `max(1, cores / 4)` dedicated threads at
  the lowest priority (nice 19 on Linux, the background quality of service on
  macOS, nothing elsewhere), and writes each batch. A file that cannot be opened
  or read, or whose track is gone, is skipped until the next pass; one that
  cannot be decoded, or is silent, is measured "none". The desktop shows
  "Measuring volume — N of M" under its import's button, apart from the
  downloads, while a pass runs. Tracks pick
  up their gain as the fields arrive (at the next window).

**Album gain, attenuation only.** `LibraryTracks::item` asks the catalog
(`playback_loudness`) for the loudness of the track's album: the
duration-weighted power average of its measured tracks, downloaded or not,

    L_album = 10·log10( Σ dᵢ·10^(Lᵢ/10) / Σ dᵢ )

A track without an album (or with a blank one, which the catalog groups by
artist, not as an album) uses its own loudness; an unmeasured track in an
album with measured ones uses the album's. The gain is
`min(0, −18 − L_album)` dB, as the linear factor `Item.gain` (`Loudness::gain`;
reference −18 LUFS). Without a loudness, or with the setting off, it is 1.0.
It never boosts: no clipping to manage, and every platform can attenuate. One
gain for the whole album keeps its dynamics between tracks, and means
consecutive tracks of an album share a gain.

**Applying it.** The desktop engine multiplies each item's samples by its
gain as it hands them out: sample-accurate at track boundaries, and for the
local output and AirPlay alike. Android and iOS cannot scale one item of a
queue, so the player's volume (`ExoPlayer.volume`, `AVPlayer.volume`) is set
to the current item's gain when the current item changes. Inside an album that
changes nothing, so the instant being a little late is not heard; between
albums with different gains it is a short step.

**When it changes.** Gains are read each time a window is built, for every
item in it: at each refill (the next track starts, the tracklist is edited),
and when the setting is toggled, which asks `Playback::refresh_items` for a
refill. Every player takes the new gains of the items it keeps: the toggle is
heard at once (on the desktop, after the half second already queued). A
measure that arrives from the measuring task or a sync applies at the next
refill.

## Alternatives considered

- **An in-memory tracklist with a database-backed main source only.** This
  still grows without bound through history, edits or a large tag added to
  the queue, and loses the tracklist on process exit. Persist all components
  and read bounded pages instead.
- **Saving only the source query.** Rerunning it after catalog changes would
  change membership, order and shuffle. Persist the frozen source and edits.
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

- **Restart playback policy**: the tracklist and the position are restored
  stopped. Media-button receivers / `onPlaybackResumption` remain unspecified.
- **The window's size**: 1 previous and 2 next to start with; to be
  measured.
- **Crossfade**: possible in the desktop player, not planned.

## Consequences

- `tape-playback` is replaced by `tape-player`; `tape-core::tracklist`
  became `tape-tracklist`. rodio and `tape-playback` left the workspace; symphonia and cpal
  come in.
- The app's playback commands (run one after the other by the playback
  worker of the library session) capture source queries, handle replacement
  confirmation and connect persistent sources to `Playback`. They do not
  poll the player for track changes. One task
  publishes the player and tracklist views from the state (the position
  anchored in it); another reads the events for accounting. The play
  buttons are only offered on tracks whose file is here.
- Tracklist persistence is a required part of playback, including large
  added sources. Its database state must survive shutdown, support atomic
  edits and restore the same ordering and identities using bounded RAM.
- The Android window player and its MediaSessionService live together in
  `crates/media/player/`, with typed UniFFI transport in `src/mobile.rs`.
- Tests: `Playback` against the simulated player (a queue played to its
  end, `Next` pressed faster than tracks start, the system's commands,
  a file gone missing, events caught up after a suspension, shuffle);
  the desktop player on the fixtures of `tape-import-export` (tracks follow each
  other without a gap, seeking, a damaged file reported and skipped).

# `tape-player`

Playing music ([ADR 0007](../../../docs/decisions/0007-playback.md)): a
tracklist and a player per platform. Two parts, as for the downloads.

- **`Playback`**, common to every platform. One per open library, for
  the library's whole life. It holds the
  [`tape-tracklist`](../tracklist) `Tracklist`, takes `Command`s, and
  drives the platform's player, which it makes through a `PlayerFactory`
  on the first command that starts or queues tracks, and again if it
  died. It gives the player a short **window**
  (the previous track, the current one, the next two), each entry with an id of its own, so a track twice in a list is told apart, never the whole
  list. When the player reports a track started by itself, `Playback`
  moves the tracklist there and sets the window again, one item further.
  It publishes a `PlaybackState` on a `watch` channel and the listens and
  problems on one ordered `broadcast` channel: `Started { track, duration_ms }`,
  `Status(PlayerState)`, `Interrupted(bool)`, `Missing`, `Failed` and
  `Error`. Status and interruption events are emitted on each change;
  the watch is only for UI snapshots. Start durations come from the
  window's Item, including restarts. The state carries the position:
  what it was, when, and whether it moves (`Position`, `Position::now`).
  Nothing polls.
- **`Player`**, a trait: plays the window, goes from one item to the next
  by itself, reports through `PlayerEvent`s on a channel given when it is
  made. Desktop, Android and iOS are implemented.

The app gives `Playback` the files through the `Tracks` trait. A track
with no file on the device is forgotten from the tracklist and reported:
only what is here plays.

`Playback::with_tracklist` accepts the library's restored `Tracklist<Occurrence>`.
It publishes the saved current entry while stopped; the first user Play or navigation
creates the native player. `source()` prepares frozen sources with stable occurrence IDs;
`PlaySource` replaces and `QueueSource` inserts them. The app owns replacement confirmation.
Closing Playback stops audio without clearing the saved tracklist.
The position in the current entry is saved with it (`Tracklist::save_position`): as
published after a pause or an interruption, as published and moved on since at close and
every 10 s while playing, and at every seek. A move to another entry saves 0, as does a
list played to its end; Stop leaves it. Restored, the state shows it and Play goes on
there; a seek while stopped moves it. Another start (a click on the current row, a
missing file skipped) begins at 0.
`Command::Clear` removes all upcoming entries, keeping history and the
current occurrence. Like `ClearQueue`, it only refills the native window and
preserves playback status and position. Both, and the other commands that only
edit the tracklist (moves, removals, forgetting and repeat), also work
before a restored native player has been created, without creating one.

Each `Item` carries a `gain` (linear, at most 1.0: volume normalization,
ADR 0007). The desktop engine multiplies the item's samples by it; the Android
and iOS players set their volume to the current item's gain.

## `SimPlayer`

A simulated player, public for the tests of other crates. Virtual time the
test moves with `SimHandle::advance`, no timers. Items last their
`duration_ms` (1 s if unknown); a file named `broken*` fails. The handle
also presses the system's buttons (`press`) and tells what the player was
given (`windows`, `items_given`).

## Tests

`tests/playback.rs`: the window, playing to the end, quick skipping and
"previous", the system's commands, missing and broken files, catching up
after the app was away, repeat, edits ahead, stop and clear, and that only
items from `Tracks` reach the player.

## Desktop player

Enable `desktop` and construct `DesktopPlayer::new(events, &outputs)`. It plays
to this computer's default output (cpal) when the `OutputSelection` holds no
speaker, else to the selected AirPlay speakers together: opening succeeds with
any reachable subset and returns an error only when none connects.
Changing the selected speakers moves every player's stream, keeping the
position; a paused player reopens on Play. Volumes are per speaker and a
volume change never moves the stream. The selection is not saved.
`AirPlaySpeakers::start(outputs)` browses `_raop._tcp` with mDNS and lists the
speakers Tape can play to (no encryption, uncompressed ALAC, no password),
except this computer's own receiver (a Mac is one); it updates the address of
a selected speaker found again elsewhere. On macOS 15 and later this needs the
Local Network permission of the app (`Tape.app`, or the terminal for
`cargo run`). The bundle disables App Nap: with only AirPlay playing, macOS
does not see Tape as playing audio and would delay the sending thread.
The feature keeps cpal, Symphonia, rtrb, rubato and mdns-sd out of builds that
do not use desktop audio.

`desktop/airplay` is Tape's own AirPlay 1 (RAOP) sender: one thread paces
352-frame ALAC packets, sent `LATENCY` (500 ms) before they play, to a group
of receivers on one timeline, answers retransmit requests and syncs every
second; another answers timing requests. Each receiver has a control thread
that makes its RTSP requests (FLUSH, volume) in order, so a slow receiver never
delays the audio of the others, and sends a `POST /feedback` after 2 s without
a request: a HomePod ends a silent session after 30 s. A failed request, or a
454 to the feedback, drops the receiver from the group; Play connects it again. Playback semantics (position, pause,
the track-boundary limit) are in `docs/decisions/0007-playback.md`.
`examples/airplay_tone.rs` plays a given file to one speaker through the whole
`DesktopPlayer` (play, pause, seek, volume), to check it by ear or microphone.

The device-free `desktop::Engine` decodes a window to interleaved f32 at the
requested rate and channel count. It prepares the next item before handing
out the current one's first frames. Each entry has its own decoder. Only
unconsumed packets and a resampling block are buffered. Handed-out samples
are dropped; previous entries keep no decoder or decoded audio. Selecting a
previous entry opens it again from the beginning.

Seeking uses Symphonia's accurate file seek. It resets the decoder and
resampler, clears buffered audio, and discards the prefix of the seek packet
before the requested sample. Seeking runs on the worker, without decoding
the preceding audio. The position follows the timestamp reached.

Opening, decoding and seeking catch unwinding panics per item. A panicking
decoder is discarded, the item reports Failed, and the next item plays.
Only the worker owns the event sender. The player handle and callbacks keep
none, so an unexpected worker exit closes the event channel even while the
handle is alive. Commands sent to a dead worker are ignored.

A worker owns the engine and output stream. It fills a lock-free ring of
about half a second. The callback consumes samples without locks or
allocations, outputs silence on pause or underrun, and publishes its consumed
sample counter and position through atomics. The worker delays Started and
Ended until consumption reaches their boundaries. Events carry the generation
of the latest applied window when emitted; dropped refills change nothing.
Prepared items are retained by occurrence id.
Conditional refills are checked against consumed boundaries while a short
atomic gate prevents the callback from crossing another boundary. Each handled
window is acknowledged with its `seq` and whether it was applied. The worker
updates its published position before sending this acknowledgement, and sends
the acknowledgement before any audio events caused by that window;
a rejected refill is acknowledged without changing playback. The
callback emits silence if the gate is held; it never waits. A window edit
keeps queued audio of the current occurrence and discards replaced upcoming audio.
Commands use a channel and never wait for decoding. Play, pause and stop
do not echo state events; playback status belongs to `Playback`.

FLAC, MP3, AAC and ALAC in MP4, and PCM WAV are supported. Ogg and Opus fail
and are skipped. Symphonia's gapless option is enabled; container and codec
support determines whether encoder padding is removed (AAC in MP4 can keep
padding). Rubato's FFT resampler converts each item's rate to the default
device rate, with its filter delay removed. Mono goes to every output
channel. Mono output averages all source channels. Stereo output uses the
source speaker layout: front left/right pass through, centre and left/right
surrounds contribute at 0.707, and LFE is dropped. A common gain normalizes
the downmix to avoid clipping. Larger outputs map matching speakers to the
conventional mono/stereo/quad/5.1/6.1/7.1 order. Unmatched source speakers
fold into nearby positions: side and rear surrounds are equivalent,
rear-centre splits to both rear speakers (or both fronts), and height and
other positions fold to the fronts or centre. LFE is retained or folded for
outputs larger than stereo. The combined contributions are normalized;
unused output speakers stay silent. CPAL provides a channel count rather
than speaker positions.

A terminal stream error closes the stream and pauses on the last consumed
frame. The next Play opens the current selection again (the default device
when no speaker is selected). A replacement with a
different rate or channel count rebuilds decoding and resumes at the saved
position. Device loss and failed reopening both report a system Pause
command so Playback reflects the imposed pause. If opening fails, the player
also logs the error and stays paused until another Play. Route changes and underruns that leave the stream usable do
not trigger recovery. System media controls are the desktop app's (`apps/desktop/src/media_controls`), not the player's.

`cargo test -p tape-player --features desktop` tests the engine with the
import fixtures, without a device. A generated ten-minute WAV checks bounded
buffers after two minutes of playback and accurate forward and backward
seeks. Counter WAVs check sample-exact joins and seeks; resampled WAVs check
rounded frame counts and absence of silence at joins. Synthetic channel
frames test downmix weights. An injected stream factory tests device loss,
failed reopening, and resuming with a different output configuration. Tests
also inject decoder panics and verify channel closure after worker exit or
panic while the player handle is alive.
To hear a short window on the default
output, run `cargo test -p tape-player --features desktop --test desktop
real_output -- --ignored`. Device buffering adds latency beyond the ring;
Started means consumed by the callback, before the hardware plays it.

## Android player

`android/` is an Expo module beside this crate. It owns Media3 1.11.1 ExoPlayer,
`TapePlaybackService` and the session controls. `src/mobile.rs` implements
`NativePlayer` through the UniFFI `PlayerHost` foreign trait. The mobile entry
point (`apps/mobile/native`) links its scaffolding into the single
`libtape_mobile.so` and installs the Kotlin host before opening the app.
Only file data sources are allowed.

Commands post to the application looper and return. Window acknowledgements
follow the window's position snapshot update and precede its item events. The pure `WindowEdits` diff keeps retained occurrences
in ExoPlayer, preserving the current position across refills. Media ids are
occurrence ids. System controls send Rust commands rather than modifying
ExoPlayer directly. Position reads extrapolate a volatile immutable snapshot,
updated on the main looper every 100 ms and on player changes.

The process owns the engine;
service destruction only detaches the session. A later user Play from the
foreground starts the service again and hosts the same session. Background
starts and media-button resumption after process death are not handled; the
tracklist and the position are restored on the next start. Only an exception or explicit Rust release closes the channel.

Window edits suppress item events until the final selection is installed.
They never change `playWhenReady` or call pause/play. A replacement inserts
its target if needed and seeks to it before removing the old current item,
so Media3 retains transient focus suppression throughout the edit. Only an
explicit Play may request focus; window updates cannot resume an interruption.
Paused preparation failures wait for Play before reporting Failed and moving
on; replacing that occurrence drops the failure. Session controls use
`ForwardingSimpleBasePlayer` with one command list: Next/Previous always
available, current-item seeks only, no prepare, playlist edits or repeat/shuffle.
Negative/unset seek positions become zero before crossing the boundary.
Typed `PlayerWindow`, `WindowItem`, `NativePlayerEvent` and `PlayerCommand`
replace hand-maintained encodings. Host exceptions close the token's channel.

`PlayerEvent::Interrupted(bool)` publishes temporary system silence through
`PlaybackState.interrupted` while preserving the user's status. Transient focus
loss resumes automatically unless the user paused meanwhile. Permanent focus
loss and becoming noisy send Pause commands. The simulator's `set_interrupted`
exercises the same contract. Stop clears interruption state in Playback,
Android and the simulator. The app uses the ordered event stream for heard
time, stamping events immediately without awaiting catalog work. A separate
writer consumes an mpsc queue, so blocked writes cannot lose interruption
edges or delay starts. If events are lost, the app ends the old play at the
last read event and ignores everything until Started. At that Started it
recovers intent and interruption from the watch snapshot; normal starts use
the last Status event. Normal close/quit flushes the play and drains writes
before task cancellation, with a logged three-second timeout for a stuck writer.
An abrupt process kill still loses unwritten time.

From `apps/mobile/android`, with the Android SDK and JDK 21 configured:

```sh
./gradlew :tape-player:testDebugUnitTest :tape-player:connectedDebugAndroidTest -PreactNativeArchitectures=arm64-v8a
```

JVM tests cover incremental edits and position snapshots. Instrumentation
uses generated local WAVs and a broken file to check acknowledgements,
natural transitions, refills preserving position, rejected stale refills,
failure recovery and final failure, explicit moves and generations, system
commands and their availability, paused failures, stop and release. Tests also
replace the last item while playing/paused, exercise real transient audio
focus loss and return (including Pause, Stop, refills and replacements during
the interruption), and destroy
and restart the service while keeping its engine and channel alive. Host Rust
tests cover the window record conversion, including full-width occurrence ids
and escaped paths. The instrumentation uses the same Kotlin engine as the
service, without requiring React Native or a catalog.

`Playback::close()` ends a session permanently, including through retained
clones and system controls: later commands are ignored, and the event stream
ends for subscribers after a final `Status(Stopped)`. The app closes playback
and drains accounting within one three-second deadline, shared by all close
callers as one drain-then-abort completion. A normal user Stop remains
resumable. Cancellation of the writer is logged as failure rather than
treated as a successful drain.

Mobile bindings use opt-in UniFFI 0.32 procedural macros.

## iOS player

`ios/TapePlayerHost.swift` implements the same host using AVQueuePlayer. All
mutations post to main; position reads use a locked snapshot updated every
100 ms. Audio-session activation/deactivation runs on a separate serial queue.
Only local file URLs enter the player. The app declares background audio.

The native queue holds the current occurrence and its future items, retaining
the matching prepared prefix across refills. Explicit moves never reuse a
partly played occurrence as a future item. Window acknowledgements follow
the window's position snapshot update and precede item events. Failed files wait for Play before being reported and skipped;
the last item stays selected at the end. Remote transport commands go back
through Rust. Now Playing includes metadata, duration, position and artwork.
Interruption handling preserves user intent, and unplugging headphones pauses.
A media-services reset closes the broken native session. Crossfade is not
implemented.

After generating iOS bindings with the mobile pod install, run the simulator
tests from the repository root (Ruby needs CocoaPods' `xcodeproj` gem):

```sh
ruby crates/media/player/ios/Tests/create-project.rb /tmp/tape-player-ios-tests
xcodebuild test -project /tmp/tape-player-ios-tests/TapePlayerTests.xcodeproj \
  -scheme TapePlayerTests -destination 'platform=iOS Simulator,name=iPhone 17'
```

These tests use the actual engine, generated UniFFI bindings and Rust static
library, with generated WAVs and corrupt audio. They cover natural transitions,
final end, matching and stale refills, prepared-item retention, failure timing,
stale notifications, Previous after seeking, interruption replacement and release.

For a physical iPhone, generate the test project with
`TAPE_TEST_RUST_TARGET=aarch64-apple-ios`, use its device identifier as the
Xcode destination, and pass `CODE_SIGNING_ALLOWED=YES`, your
`DEVELOPMENT_TEAM` and `-allowProvisioningUpdates`. The separate test app
uses generated WAVs and never opens the Tape library. The harness links the
Rust archive by its full path so Xcode cannot select a neighboring dylib.

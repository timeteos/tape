# 0018. Remote playback control

- Status: Accepted. Desktop and mobile controllers implemented.
- Date: 2026-12-17

## Context

A phone and a computer have the same Tape library open on the LAN. The
computer is connected to speakers. From the phone, the listener wants to
see what is playing, queue an album and rearrange the next few tracks.
The phone may have none of the audio files. It may also be playing something
of its own.

Tape already shares catalog metadata and reports of file possession
([0001](0001-operation-log-and-replication.md)). Each device has its own
persistent tracklist and plays files from its own storage
([0007](0007-playback.md)). The phone needs a way to operate that existing
player without taking ownership of its state.

## Decision

### 1. One selected player per controller

Every device keeps its local player. In the open library session, each
controller independently selects this device (the default) or another active
member by library device ID. Selection changes which player the interface
shows and controls. It leaves sound and both tracklists untouched.

Both desktop and mobile can control a reachable library member. On desktop
the player picker is reachable even when the local player bar is hidden. It
lists this device and reachable players, including idle
ones, with the current title, artist and playback state where applicable.
Play or pause on a row addresses that player without changing selection.
Selecting the row changes the target throughout Tape.

On desktop the speaker key opens the picker. While idle, the window header
shows it when a peer is reachable or a remote player is selected. Keep
the selected player visible while it connects. The player name appears
beside the playing track. The same menu groups this computer’s system
output and AirPlay speakers separately below the players. Native media keys
always control local playback.

On mobile the mini-player and Now Playing share one device control. The picker puts
“This device” first, with an Audio output row that opens the system route
picker for this phone. Changing the output leaves the selected Tape player
alone. When this phone is selected and no other player is reachable, the
control opens the native picker directly during playback. While this phone
is selected and idle, the mini-player shows nothing even if peers are
reachable: a new user starts from their own library, not from a desktop's.
Controlling a desktop then starts from Now Playing, once a track has been
loaded here. A selected remote player keeps its control while idle, the way
back to this phone. Now Playing keeps the control whenever a peer is
reachable.

While a remote player is selected, mobile's availability marks (section 6)
draw a small screen in the accent colour instead of the check, its left half
filled for a partial collection. A track that device lacks shows the
crossed circle of a file no device can provide. Detail pages put the screen
before "4/10 on <name>". Picking a remote player shows a strip under the status bar, above
every screen including Now Playing, for 3 s or until tapped: "Showing
<name>'s files". Reconnecting, returning to this device and a session that
starts with a remote selected show none.

Only the picker shows remote volume. Each reachable desktop reports its
active outputs with its playback summary, even while idle. The phone can
adjust them without selecting that player. A drag previews the percentage
and sends one absolute level on release, bound to the peer, player session
and output ID. A changed output rejects the request. The next summary
reflects external adjustments.

For computer playback, change the default system output volume. This
affects other applications using it too. Linux uses WirePlumber’s `wpctl`,
macOS uses Core Audio and Windows uses endpoint volume. Hide the slider
when the desktop cannot read or control the output. For Tape’s direct
AirPlay playback, expose one level per selected receiver using the desktop’s
existing speaker controls. Output selection stays on the desktop. Phone
volume keys always control the phone.

The mini-player and Now Playing identify the remote device by name. Reuse
the existing transport controls, tracklist page, catalog play buttons and
queue actions. Show the target name in replacement prompts. Browsing,
metadata edits, downloads, file removal and native media controls (lock
screen, headset, widgets and media keys) remain local. A controller can
close or switch away while the target continues playing.

If the target becomes unreachable, mark it connecting, disable commands and
retry for 5 s in the foreground, with fresh state on reconnection. Then select
this device again, without an error message: the remote player just goes away.
The user picks it again to come back. Never redirect a pending action to
another player. Closing or changing library ends the session and clears selection
([0010](0010-changing-library.md)).

### 2. Symmetric protocol, different platform lifetimes

`crates/net/remote` (`tape-remote`) carries requests over `tape-network`,
bounds concurrent handlers and cancels abandoned watches. A command that
has arrived still finishes if the controller stops waiting. Both roles are
available on every platform. `tape-app/src/remote` defines the playback
messages, runs the client and server, checks membership and projects the
selected player into the UI ([0002](0002-crate-layout.md)). Keep networking out of
`tape-player` and `tape-tracklist`.

The server always reads and commands its **local** player, even while its
own UI controls a third device. The device producing sound owns the playback
clock, audio output, repeat mode, tracklist edits, persistence and listening
records. It serializes local and remote commands through the same playback
logic. Observing playback never records another listen.

Use the authenticated peer identity from [0004](0004-network-and-pairing.md).
Require an active membership in the open library for both reads and commands.
The transport also admits unknown keys for synchronization, so a successful
connection alone is insufficient. Recheck authorization before returning
a pending watch or applying a command. End watches when membership or the
library session ends.

Desktop keeps listening while Tape runs. A phone withdraws its announcement
and closes its listener on leaving the foreground. An existing connection
can survive, but the OS may suspend the app. Mobile controllers refresh
on foregrounding. Reliable background control of a phone, playback handoff, streaming and synchronized audio across
devices are outside this first implementation.

### 3. Observe only what the controller needs

- While the picker is open, fetch small playback summaries from reachable
  members. Include enough display metadata to identify a track even if the
  controller has yet to receive it through replication.
- For the selected player, fetch current state and long-poll over HTTP with
  the last observed revision. Return changes or a bounded timeout. Include
  the track occurrence, position, duration, transport state, repeat mode and
  tracklist revision. Advance the displayed position locally using elapsed
  monotonic time while playing. Correct it on fresh samples.
- Keep one bounded page for Now Playing and the tracklist at a given revision,
  including the total length, current position and queue boundary. Keep
  each controller's scroll position independent of the target UI. Discard
  stale pages and refresh on edits or advances.

Bind requests and responses to the target and its current playback session.
Discard late responses after a selection change, including switching away
and back. A restarted target issues a new session identity.

### 4. Commands and concurrent edits

Send explicit resume or pause, stop, previous, skip, seek and repeat commands.
Support jumping to an entry, moving or removing it, clearing the queue or
upcoming tracks, playing immediately, Play Next and Add to Queue. Preserve
the history, queue and next-up semantics of [0007](0007-playback.md).

Apply [0015](0015-state-versioned-commands.md) at the device that owns each
piece of state. The controller checks its catalog version before capturing a
source. The target checks its own occurrence token for a seek and tracklist
version for positional edits. A stale operation refreshes the UI without
applying it to a different song or row.

Serialize commands per target, including picker actions. The player remembers
the last sequence number for each of the 32 most recent controller sessions
per peer. A definite refusal reports the error and keeps later actions.
A transport failure leaves the outcome uncertain.

Commands are transient. Keep them out of the replicated log and never queue
them for later delivery. Identify commands by controller, session and request
ID so duplicate delivery cannot skip twice or insert twice. If a reply is
lost, refresh state before offering another action. Never automatically
reissue an uncertain command as a new request.

### 5. Play from the controller's catalog

The controller's Rust core captures the album, artist, tag or listing query
with its filters, sort order, requested start track and playback order as
applicable. Send ordered IDs for an explicit selection. The target resolves
the description against its own catalog, applies its local eligibility rules
and freezes the resulting source as for local playback. The target's open
screen has no bearing on the request.

Replication lag can change the resulting membership or order. If the
requested starting track is unavailable or nothing can play, report that
failure and leave the existing tracklist intact. Playing never starts a
download. The target handles actual file-open failures as for local playback.

When replacement requires confirmation, the target retains the captured
request and returns a prompt to the initiating controller. Bind the answer
to that controller, target session and pending request. Reject stale answers
if another edit has changed what would be erased. Cancellation, expiry or
disconnection leaves the current tracklist alone. A confirmed replacement
uses the existing atomic replacement path.

### 6. Display availability separately from filtering

Keep `tracks.on_device` maintained directly from local storage. A newly
downloaded file can play before its acquisition report is written. Keep the
existing local-only filter for local playback. While controlling a remote
player, suspend that filter and hide its toggle. Restore the user's setting
on returning to local playback. Other catalog filters and sorting still apply.

For a remote target, trust the local catalog's `remote_storage(blob_id, device)`
reports. No network or disk probes. A report can be stale. The UI shows
reported possession, and the target decides what it can play.

Page and sort the listing first. Match the resulting track rows against
the existing composite key. For album and artist badges, count matching
tracks for the requested groups, crediting each listed track artist once
([0017](0017-track-artists.md)). Include Home, rail samples and detail
pages. On an artist page, count only the displayed artist's tracks within
each album, for both numerator and denominator. Long-pressing that album
still addresses the entire album. Count distinct tracks per tag when the
device or file reports change, independently of tracklist scrolling.
Search results and history use a separate bounded lookup for swipe actions.

On album, artist and tag tiles a check means all tracks are available,
a half-disc means some, and no mark means none. Mobile draws the remote
player's screen instead (section 1). Show counts on detail pages.
Disable playback and queue actions for collections with no playable tracks.
If reports are stale and the target resolves an empty queue source, report
the error without modifying playback. Keep downloads and removal local.

Bound additional application memory by the requested windows and any
explicitly capped cache. Reuse overlapping rows, invalidate results when
the target, catalog or file reports change, and avoid loading all reported
files into memory. Filtering by remote availability would require applying
the predicate before pagination and is deferred.

## Alternatives considered

- Replicating player commands would allow a disconnected device to execute
  old actions on reconnect. A shared tracklist would also prevent independent
  playback.
- A separate remote-control screen would duplicate tracklist editing and
  require another way to queue music from catalog pages.
- A whole-device hash set with album and artist counts made scrolling fast
  in the desktop prototype. Its memory and rebuild cost grow with the
  selected device's holdings. Separate SQL queries for each page slowed
  album browsing. Benchmark integrated lookups and bounded reuse before
  committing to additional persistent aggregate tables or indexes.

## Consequences

The following are verification goals for simulated peers and players. Cover lost
replies, duplicate delivery, competing edits, stale seeks, replacement
confirmation, membership removal, target restarts and library changes.
Verify that a controller cannot accidentally control itself or forward a
command to a third device.

Compare local and remote page loads, scrolling, device switching and peak
memory on small and large libraries with sparse and dense file reports.
Measure the cost of updates during sync as well as steady browsing. Verify
mobile-to-desktop control with the phone backgrounded and reopened, with
the desktop disconnected, and with an idle local player.

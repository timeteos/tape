# tape-app

`tape-app` is the application shell between UI adapters and the Tape domain crates.

The crate is being rebuilt around an explicit state machine. The UI only receives views and
mode-scoped command senders for the active state. Runtime nodes, managers, DB connections, and
controller logic stay inside `tape-app`.

## State Shape

`TapeApp` owns a single top-level runtime state:

```rust
enum TapeState {
    Loading(RuntimeNode<String>),
    Error(String),
    Setup(SetupState),
    App(AppState),
}
```

There is no second stored mode field. `TapeMode` is derived from `TapeState`.

The UI reads the current state through `TapeApp::view_state()`:

```rust
enum StateView {
    Loading(ViewNode<String>),
    Error(String),
    Setup(CommandView<SetupCommand, SetupView>),
    App(CommandView<AppCommand, AppView>),
}
```

`RuntimeNode<T>` is the internal publisher. `ViewNode<T>` is the UI snapshot plus watch receiver.
`CommandSender<C>` is mode-scoped and rejects stale setup/app commands after the top-level state
changes.

## Ownership

App-wide and mode-local DB ownership are separated.

```text
TapeAppInner
  ConfigStore       app/config DB connection
  TapeState

AppState
  Library           active library catalog connection
  RuntimeNode       player, catalog, tracklist, search, tags, status,
                    library info

SetupState
  RuntimeNode       setup status
```

`ConfigStore` owns the app DB connection used for library records, settings, and future persisted
app state.

`LibraryInfo` is value metadata. `Library` is the active library handle: `LibraryInfo` plus a
`tape_catalog::Catalog` for that library. A library catalog only exists inside `AppState`,
so setup mode cannot accidentally query app-mode catalog state.

The databases use Turso (`turso`, pinned). A Turso connection serves one task at a time, so the
app database's connection (shared by `ConfigStore` and the device storage) is behind a lock that
every read and write takes, and the catalog reads on pooled connections of its own.

## Views

App mode publishes granular nodes:

- player
- catalog
- tracklist
- search
- tags
- status
- library info

There is no root app view node. A controller that rebuilds projections after DB changes publishes
the affected nodes directly. `AppState::refresh()` exists for the case where all current app nodes
need to notify subscribers again.

Search and catalog are different projections:

- `SearchPalette` answers the palette on its own node; it changes no listing.
- `SetCatalogQuery` drives the catalog view projection.
- `SetLocalOnly` narrows the track, album and artist lists to what is on this device, together
  with the tag selection. Album and artist pages ignore it.

Catalog queries use one focus/filter at a time. Album and artist views intentionally show the full
discography for that item rather than combining tag filters with detail views.

## Controllers

`controller/mod.rs` is the top-level command gate. It matches the queued command with the current
`TapeState`, so a setup command is only handled by `SetupState` and an app command is only handled
by `AppState`.

App-mode handling is split by domain:

```text
controller/
  mod.rs
  app.rs
  setup.rs
catalog/
  mod.rs
  search.rs
  tags.rs
playback/
  mod.rs   (commands to tape-player's Playback, player and tracklist views)
```

The mode router owns the obvious command match. Domain files own the actual work:

- call managers and subsystem crates
- query DB connections owned by `ConfigStore` or `Library`
- build view models
- publish the nodes affected by the command

Top-level state transitions stay on `TapeApp`. For example setup import can open a `Library` and
enter app mode; a catalog command only needs `AppState`.

## Current Scope

This source tree is a compiling architecture skeleton. Some manager methods and domain controller
operations are intentionally placeholders while the controller shape is being validated.

The current public surface centers on:

- `TapeApp`, `TapeAppConfig`, `StateView`, `TapeMode`
- `SetupCommand`, `AppCommand`, `CatalogQuery`, `CatalogFilter`
- `SetupView`, `AppView`, `ViewNode`, `CommandView`
- `LibraryInfo`, `Library`
- view models in `src/view_models.rs`

## Syncing with other devices

`src/devices/sync.rs`, see [ADR 0004](../../docs/decisions/0004-network-and-pairing.md):

- the config store keeps this device's key pair (a new one when the data
  turns up on another machine), each library's global id, and the last
  addresses of other devices;
- `TapeAppConfig::network_port` turns syncing on (`None` in tests unless
  they need it, `0` for any free port);
- each open library serves the replication protocol and syncs with its
  members (the `devices` of its catalog) at once, every 30 s and shortly
  after each local change; operations received from others refresh the
  views;
- `AppCommand::InviteDevice` shows a pairing code in `LibraryInfoViewModel`
  and makes the device that uses it a member; `SetupCommand::JoinLibrary`
  creates the library from a code and syncs it; `AppCommand::RemoveDevice`
  removes a member for good;
- each member in `LibraryInfoViewModel::devices` carries its sync status
  (`DeviceSyncViewModel`): the running sync's progress, the last success,
  and the last problem (unreachable, interrupted, library not open there,
  a clock ahead, or an error), updated page by page from the replicator's
  `activity()`.

## Downloading files

`src/files/downloads.rs`, see [ADR 0005](../../docs/decisions/0005-downloads.md):

- `AppCommand::Download(DownloadScope)` (a track, a selection of tracks,
  the track of a file shown in the downloads, an album, an artist, a tag or
  the library) downloads the audio and cover files this device
  lacks (a track alone: its missing file too); `CancelDownloads(scope)` and
  `CancelAllDownloads` stop them; `DeleteFiles(scope)`
  (`src/files/cleanup.rs`) deletes the scope's audio files;
  `TapeApp::plan_download` / `plan_removal` give the numbers to confirm
  first;
- the downloads are in `AppView::downloads`
  (`DownloadsViewModel`, published 4 times a second at most), each track
  row's file in `TrackRowViewModel::file` (`FileStatus`), and each album's,
  artist's, tag's and the library's in `CollectionFiles`; when a file's row
  changes (`DownloadState::generation`) the visible views are read again;
- `AppShelf` is what this device serves to ticket holders (the files the
  open library uses that it has), `AppStore` puts downloads in the app's
  folders and records them in the device storage (`tape-storage`),
  `MemberSources` gives the members of the open library and their
  addresses;
- the downloader is the platform's (`tape_downloader::platform`), compiled
  per platform: the app does not choose it.

## Reporting files

`src/files/reports.rs`, see [ADR 0001](../../docs/decisions/0001-operation-log-and-replication.md),
`AcquiredFile`: the one place that writes the reports of the audio files
this device has. `report_present` writes those the library uses, the device
storage has as `present`, and are not reported yet. It is called after an
import, when a download finishes (`start_file_reports` listens to
`AppNetwork::finished`), when a download is asked, and by `catch_up` when
the library opens.

## Playback interruptions

`PlaybackState.status` is the user's intent. Temporary system silence is
reported separately as `interrupted`; it does not turn Playing into Paused.
Listen accounting treats that silence like a pause in heard time, without
ending the play. When an interruption ends, heard time resumes only if the
user still intends to play. A user Pause during an interruption stays paused.

Listen accounting consumes `Playback::events()` in order: Status, Interrupted
and Started (with the Item's duration). It stamps events immediately and
updates accounting without awaiting catalog I/O. A separate writer task
receives writes over mpsc. The UI watch state does not drive heard time.
If the broadcast reader lags, it ends the old play at the last event's time,
flushes known heard time, and ignores events until Started. At that Started,
intent and interruption are recovered from the watch snapshot; elsewhere a
start does not imply Playing. This prevents a lost start or interruption from
charging another track's time to the old play.

Normal library close and app quit flush the play and drain queued writes while
the catalog is open, before aborting session tasks. The wait is bounded to two
seconds and logs if the writer is stuck. The desktop quit hook and app-drop
fallback both use this shutdown path; a process kill still loses unwritten
time. Tests cover lost starts/interruptions, a blocked writer, graceful drains,
close while playing, real catalog writes on close/quit, and the timeout.

Shutdown runs once per session. Every concurrent close waits for that same
drain-then-abort operation. Playback commands hold a shared guard throughout
execution; shutdown acquires the exclusive guard before marking closing and
stopping playback. Later commands are rejected before looking up or creating
a player. Playback is closed permanently, so stale clones and late system
controls cannot restart it. The two-second writer bound starts after commands
finish. Cancelled writer completions are logged as failures while healthy
writers are still drained.

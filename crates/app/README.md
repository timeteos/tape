# tape-app

`tape-app` is the application shell between UI adapters and the Tape domain crates.

The crate is built around an explicit state machine. The UI only receives views and
mode-scoped command senders for the active state. Runtime nodes, DB connections and
controller logic stay inside `tape-app`.

## State Shape

`TapeApp` owns a single top-level runtime state:

```rust
enum TapeState {
    Loading,
    Error(String),
    Onboarding(OnboardingState), // holds the Device
    App(AppState),     // holds the Device
}
```

There is no second stored mode field. `TapeMode` is derived from `TapeState`.

`TapeApp::open` builds the app's runtime and returns at once, in `Loading`. A task on that runtime
opens the device (`Device::open`) and its active library, then installs `Onboarding` (no library, or one
that does not open), `App`, or `Error` (the device database cannot be opened, or the library's first
views cannot be read). `open` itself fails only when the runtime cannot be built. Once quitting has
begun, the task installs nothing.

The UI reads the current state through `TapeApp::view_state()`, and reads it again each time
`TapeApp::watch_session()` changes:

```rust
enum StateView {
    Loading,
    Error(String),
    Onboarding(CommandView<OnboardingCommand, OnboardingView>),
    App(CommandView<AppCommand, AppView>),
}
```

`RuntimeNode<T>` is the internal publisher. `ViewNode<T>` is the UI snapshot plus watch receiver.
`CommandSender<C>` is mode-scoped and rejects stale onboarding/app commands after the top-level state
changes.

## Ownership

App-wide and mode-local DB ownership are separated.

```text
TapeAppInner
  TapeAppConfig, TapeAppServices   what the app was opened with
  TapeState
  the runtime, the command queue, the session watch

Device (src/device.rs), one per app, Arc-shared by OnboardingState and AppState
  identity          this device's key pair
  name              its name, read again from the platform
  store             ConfigStore: the device database, and the device storage
  row_changes       each change of a downloading row
  network           Option<Network>: None when syncing is off
    lan, peers, discovery, downloads

AppState
  Device
  Library           active library catalog connection
  RuntimeNode       player, catalog, tracklist, search, tags, track tags,
                    status, library info, downloads
  SessionTasks      the session's background tasks

OnboardingState
  Device
  RuntimeNode       onboarding status, joining (pairing, first sync, opening)
```

Two lifetimes. The device (`Device`: its database, the device storage, the network listener, the
trusted peers, the downloads) opens once, before any library, and holds nothing of a session.
Only the states that use it hold it: `Loading` and `Error` have none. A session (`AppState`, one
open library) listens to it: it follows the downloads' published state and the device storage's
row changes, and gives its library with each download it asks for. Never the reverse.

`Network` is present or absent as a whole: syncing is off when `TapeAppConfig::sync` is false or
the network cannot start, and then there is no listener, no trusted peers, no discovery and no
downloads. The network asks the OS for its port; the app never chooses one.

A transition stops the world ([ADR 0010](../../docs/decisions/0010-changing-library.md)): the open
library is closed completely (playback closed, listens written, tasks aborted, within three
seconds) before the next state is installed. A task still running past that deadline holds only
its own library.

`ConfigStore` shares the device database with file storage. Its Toasty models cover library
records, settings and peer addresses.

`LibraryInfo` is value metadata. `Library` is the active library handle: `LibraryInfo` plus a
`tape_catalog::Catalog` for that library. A library catalog only exists inside `AppState`,
so onboarding mode cannot accidentally query app-mode catalog state.

The databases use Turso (`turso`, pinned). Toasty leases the device database's sole connection
for each query or transaction. The catalog has its own readers and writer.

## Views

App mode publishes granular nodes:

- player
- catalog
- navigation (`navigation`): every stack of pages and the stack shown
- detail (`detail`): the album or artist on top of the stack shown, with the id of its entry
- tracklist
- search
- tags
- track tags
- status
- library info
- listening statistics (`listening_stats`)
- ranking (`ranking`): a duel between two tracks and the Elo ranking
- home (`home`): `None` while the home page is not shown
- downloads

There is no root app view node.

`CatalogCommand::ShowListeningStats { range }` publishes whole-library
statistics on `listening_stats`, once per request. `StatsRange` is the last 7,
30 or 365 days, today included, or everything since the first listen;
`ranges` lists those worth offering: 7 and 30 days always, a year once listens
go back further than 30 days, ever once they go back further than a year; a
range not offered is read as the longest one offered. `ListeningStatsViewModel` carries totals, the
seconds of as many days just before, every bucket of the range (days for 7
and 30 days, weeks counted back from today for a year, months since the first
listen), top five artists, albums, tracks by listens and by time, and named
devices. It ignores listing filters and does not refresh on data changes.
`TapeApp::listening_stats(range)` reads the same view model once and returns it, without
publishing a node (the mobile statistics screen reads it so).
`TapeApp::listens_csv(range)` gives the range's listens as CSV, one row each.
Grouping by day uses the current local UTC offset for the entire range, so
days across DST are approximate.

`CatalogCommand::ShowRanking` picks a duel and publishes it on `ranking` with
the `RANKING_ROWS` best-rated tracks, once per request (`src/ranking/`).
`CatalogCommand::DecideDuel { left, right, outcome }` rates both tracks
(`Catalog::decide_duel`) and shows the next duel; it is ignored unless that
duel is still the one shown, so a double click decides once.

[How Tape chooses track duels](RANKING.md) explains the displayed Elo
scores, how the app learns from wins, losses and draws, and how it picks
pairs to reduce uncertainty near the top of the ranking.

Like the statistics, the ranking does not refresh on data changes. A duel
writes nothing any listing shows, so it does not refresh them either.
`CatalogCommand::PreviewDuelTrack { track, at }` plays a track of the duel
shown from `at` (a click on its bar), or from where it was left, or pauses
it, on a player of its own, not `Playback` (`src/ranking/preview.rs`): each
track keeps its place, the main player pauses when a preview starts and the
preview pauses when the main player starts. `StopDuelPreview`, or a new duel,
stops it.

Home is a catalog state requested with `CatalogCommand::Show(RequestType::Home)`.
It covers the whole library, with no tag selection or listing. The catalog
projection publishes `CatalogViewModel::Home` on the catalog channel and
refreshes it on data changes, play intents and listens while it is shown.
The view holds at most `HOME_ITEMS` per section. It shows recent play intents,
recently imported albums, albums with the equivalent of two or more full listens
and no listens in the past 30 days, and recently updated tags. Closing an album or artist
opened from Home returns to Home. Desktop sets `TapeAppConfig::opens_on_home`
to compute Home before publishing the first library view. Mobile requests
Home when its tab gains focus.

The catalog, tags and search views are projections (`src/projection.rs`): a command never computes
them. It changes what to show (`CatalogState`, the text searched) or the library's data, says so
(`AppState::update_catalog_state`, `AppState::data_changed`, `Projections::search`), and returns.
One task per session computes the catalog, detail and tags views, another the search, each for the latest
request only; a change made while one computes makes it compute again. So a slow query never holds
up the next command, and the view published last is never older than the last change. Background
work that changes the data (sync, imports) calls `data_changed` too; work that only changes
which files are here (downloads, deletions) calls `files_changed`, which the task follows at
most once a second.

One function, `projection::compute_library`, computes the catalog, detail and tags views for the data and
the `CatalogState` as they are, unless they already show them. Opening a library calls it once
before the `App` state is installed, so the library first appears with its content; the session's
task then calls it on each change. A failure of that first call is a failure to open the library.

Search and catalog are different projections:

- `SearchPalette` answers the palette on its own node; it changes no listing.
- The catalog commands change `CatalogState` (`src/state/catalog_state.rs`), which the catalog
  view projection follows.

`CatalogState` holds the listing and the stacks of pages opened over the screens
([ADR 0016](../../docs/decisions/0016-navigation.md)):

```rust
struct CatalogState { version: CatalogVersion, library: Listing, navigation: Navigation }
struct Listing { shown: Shown, local_only: bool, range: Range<usize> }
enum Shown { Home, Tracks { selection: Option<TagSelection>, sort }, Albums { sort }, Artists }
struct Navigation { stacks: StackId -> (NavigationVersion, Vec<Entry> (top last)), shown: Option<StackId> }
enum StackId { Home, Library, Search, Picker, Desktop }
enum Route { Album(AlbumId), Artist(ArtistId), Tag(TagId), Listing(GroupBy) }
struct Entry { id: EntryId, route: Route, title: String, track: Option<TrackId> }
```

The listing follows the stack shown: its topmost `Tag` or `Listing` route, else Home for the Home
stack, else it stays as it is (`CatalogState::follow_stack`). The version is bumped only when that
choice changes, so an album pushed over a tag, and Back from it, compute nothing for the listing,
or when a `Push` adds the listing already listed away from its first rows: it starts there again.
The projection resolves the top entry of the stack shown (`projection::resolve_top`) and publishes
`AppView::navigation` (every stack, the one shown) and `AppView::detail` (`Detail { entry, item }`,
the album or artist on top). `Navigation::version(stack)` changes when an entry is added to that
stack or removed from it, the projection's removals included, and only then. A top album or artist with no tracks left, and a tag that no
longer exists, is removed, and the entry under it is resolved in turn, so an entry gone while
covered is removed when uncovered. A top entry that fails to load stays: the error is published and
the detail is cleared, unless it was that entry's (a failed refresh keeps it). When the top album disappears and all of its last shown
tracks belong to a single other album, the entry takes that album's route (same `EntryId`). The
top entry's title becomes the loaded name. The resolved stacks are written back to the state under
the lock that checks it is the one computed for. A failed catalog query leaves the current
projections in place. Query errors are reported through app status.

Every listing comes by ranges of rows ([ADR 0012](../../docs/decisions/0012-paged-listings-and-rail.md)):
the view holds the `range` the UI asked for, at most `MAX_ROWS` rows whatever range is asked, with
the listing's `total_count` and `totals`; covers and file counts are looked up for those rows only.
Each listing's view also has a `rail`
(`ListingRail { step, ticks }`): the value of the first sort key (`SortValue`: text, year, duration)
at rows `0, step, 2*step, ...`, at most `RAIL_TICKS` of them, for a navigation rail
(`Catalog::track_rail`, `album_rail`, `artist_rail`; none for a track number or a tag's order). It
is kept, like the count and totals, while only the range changes, and read again when the sort (any of its
keys) does (`catalog::Known`). Every catalog view publishes a `CatalogVersion` token
([ADR 0015](../../docs/decisions/0015-state-versioned-commands.md)), bumped on view, filter or sort
changes and preserved across paging and data refreshes.

- `Show(RequestType)` selects Home, an All Music grouping, or a tag track list, keeping the current
  `local_only` flag (the desktop's rail; the stacks are left as they are). It restores the view's
  last window if its `(shown, local_only)` spec still matches. Deleting the last selected tag returns
  to the last All Music grouping.
- `SetLocalOnly(bool)` toggles the "only on this device" filter on the current listing.
- `Push { version, stack, route, title, track }` pushes the page on `stack` (it does not show it);
  if the top has the same route, that entry takes the new track and keeps its title instead. It is
  dropped unless `version` is the stack's. A listing or tag it adds on the stack shown starts at its
  first rows. `Close { stack, entry }` removes the entry and those over it (nothing if it is not in
  the stack). `CloseAll(stack)` empties the stack, `ShowStack(stack)` shows it. Only `Push` carries
  a version. Album and artist pages ignore tag selection and `local_only` and show the whole album
  or artist.
- `SetRange { version, range }` asks for other rows of the current listing. Applied only when
  `version` matches `CatalogState::version` and a listing is shown.
- `SortTracks { version, first }`, `SortAlbums { version, first }` put a key, in the
  given order, first in the listing's sort and remember it for the view: its key leaves the place it
  had, or the last key goes; a trailing track number stays in place and the preceding
  key goes instead. The other keys keep their order and break ties. Track sorts
  have four distinct keys and album sorts have three. The default track sort is artist,
  album year, album title, then disc and track number. The default album sort is artist
  sort name, album year, then album artist name. Dropped unless `version` matches
  `CatalogState::version`.
- `TrackSort::TagOrder` is the order of a tag's tracks
  ([ADR 0001](../../docs/decisions/0001-operation-log-and-replication.md), "Positions in a tag"),
  for a selection of exactly one tag. It has no direction: a reversed playlist means nothing to
  the user, and rows are dragged in its order. A selection of one tag never seen sorts by
  `tag_track_sort()` (tag order, artist, track year, then disc and track number);
  every other keeps `default_track_sort()`.
  `SortTracks` with `TagOrder` is dropped for any other selection, and a remembered `TagOrder` is
  left out of the query when the selection is not one tag. A selection of one tag filters with
  `has_tag`, the filter the catalog's tag order needs.
- `AlbumViewModel::year` and `AlbumRowViewModel::year` are the album's year as the catalog's
  `albums` view has it (the earliest of its tracks').
- `CatalogCommand::DeleteTracks(DownloadScope)` deletes the scope's tracks from the library for
  every device (`DeleteTrack` operations, one write). Their downloads stop and their audio files
  go from this device (`files/cleanup.rs`, with the safety rules of `DeleteFiles`), the track
  playing included; a file another track of the library, another library on the device, or the
  user's own folders hold stays. The playing track is then handled as one deleted on another
  device: the player view drops it. Covers stay in the device storage; nothing sweeps them
  (only leaving a library does). `RemovalPlan::scope_tracks` counts the scope's tracks, whether
  their file is here or not.
- `TagCommand::AddAlbumsToTag { tag_id, album_ids }` and `AddArtistsToTag { tag_id, artist_ids }`
  add the tracks of these albums or artists, one after the other, each in its page's order,
  as `AddTracksToTag` does.
- `TapeApp::collections_track_ids(pages)` lists the tracks of albums and artists the same
  way, each once: the desktop edits a selection of albums or artists with it.
- `TagCommand::MoveTracks { tag_id, track_ids, placement }` moves tracks of a tag (keeping
  their order relative to each other) just before or after a track of it (`Placement`); the
  listing follows.
- `PlaybackCommand::PlayCollection(page, order)` plays the specified album or artist
  independently of the listing.
- `PlaybackCommand::PlayTag(tag_id, order)` plays a tag in its track order (or shuffled)
  independently of the listing and the tag selection; unless it starts at a given track, it records the tag as a play intent.
- `TagCommand::CreateTag { name, with: Option<NewTagContent> }` creates a tag and, in the same
  step, puts a track (`NewTagContent::Track`) or an album's tracks in their order
  (`NewTagContent::Album`) in it.

The catalog view and "play this track" read the tracks shown from the same function,
`catalog::listing_tracks_query`. The albums and artists listings list their tracks in one fixed
order (artist, album, track number, title), whatever their own sort.

## Controllers

`controller/mod.rs` is the top-level command gate. It matches the queued command with the current
`TapeState`, so a onboarding command is only handled by `OnboardingState` and an app command is only handled
by `AppState`.

The code is grouped by feature; a feature's folder holds its command handlers and its background
tasks:

```text
controller/   the gate (mod.rs) and the two routers: app.rs (by owner), onboarding.rs
device.rs     Device and Network: what exists once per device
state/        TapeState's modes: app.rs (AppState), onboarding.rs, catalog_state.rs
store/        config_store.rs (the device database), library.rs, library_storage.rs
catalog/      the catalog views (mod.rs), search.rs, tags.rs
navigation.rs the page stacks (ADR 0016)
playback/     commands to tape-player's Playback, the player and tracklist views,
              and listen accounting (mod.rs), listens.rs, source.rs
devices/      members and invitations (mod.rs), sync.rs, replication.rs, create_library.rs,
              join_library.rs, leave.rs, device_name.rs
files/        downloads.rs, cleanup.rs, arrivals.rs, imports.rs, importer.rs, images.rs
```

`AppCommand` is grouped by owner: `Playback`, `Catalog`, `Files`, `Imports`, `Tags`, `Devices` and
`Notifications` (each a `*Command` enum), plus `LeaveLibrary`. `controller/app.rs` is only the
routing: one arm per group. Each group's own `match` is in the module that owns it.

Two owners have a serial worker, a task of the library session (started with the other session
tasks, aborted when the library closes): playback and files. The controller only puts their
commands in the owner's queue (`AppState::queue_playback`, `queue_files`) and goes on; the worker
takes them one by one, in the order queued, and runs the handler to its end. So a slow command (a
whole library to download, many files to delete, a play that reads the whole listing) holds only
the later commands of its owner, never the controller, and two commands of one owner never swap
(download then cancel, play then pause). A handler's error is logged and published in
`StatusViewModel::last_error`, as for the controller. The queue's receiver waits in `AppState`
until the tasks start, since the state is built before them.

Order is kept inside an owner, not between two owners with a worker: a play and a deletion
dispatched one after the other may run in either order. Commands the controller runs itself are
done before the next command is routed. For playback, the controller captures the listing query
when it handles `Play(Order)`, before queueing the internal `PlaybackRequest`. Thus "show A,
play, show B" plays A even when the worker runs after B opens. It captures the query, not the
database contents: the local track IDs are resolved when the worker runs.

The controller still runs the other groups itself, in the order dispatched: catalog commands
change `CatalogState` or signal the projections (statistics read and publish once), imports only queue, tags, devices and
notifications are short. `LeaveLibrary` also runs there, and calls `files::downloads::cancel_all`
directly: it stops the world ([ADR 0010](../../docs/decisions/0010-changing-library.md)) and does
not wait behind the files queue.

Feature files own the actual work:

- call the store and subsystem crates
- write to the library, then say that its data changed
- build view models and publish the nodes that are not projections (player, tracklist, status,
  library info, downloads)

Errors are a type (`AppError`, `src/error.rs`): a handler's error is published in the active
mode's `StatusViewModel::last_error`, and the UIs show its `Display` text.

Top-level state transitions stay on `TapeApp`. For example onboarding import can open a `Library` and
enter app mode; a catalog command only needs `AppState`.

## Public surface

- `TapeApp`, `TapeAppConfig`, `TapeAppServices`, `StateView`, `TapeMode`, `Session`
- `OnboardingCommand`, `AppCommand` and its groups (`PlaybackCommand`, `CatalogCommand`,
  `FileCommand`, `ImportCommand`, `TagCommand`, `DeviceCommand`, `NotificationCommand`)
- `OnboardingView`, `AppView`, `ViewNode`, `CommandView`, `CommandSender`
- `LibraryInfo`, `Library`
- view models in `src/view_models.rs`

## Syncing with other devices

`src/devices/sync.rs`, see [ADR 0004](../../docs/decisions/0004-network-and-pairing.md):

- the config store keeps this device's key pair (a new one when the data
  turns up on another machine), each library's global id, and the last
  addresses of other devices;
- `TapeAppConfig::sync` turns syncing on (off in tests unless they need
  it); the network asks the OS for its port;
- each open library serves the replication protocol and syncs with its
  members (the `devices` of its catalog) at once, every 30 s and shortly
  after each local change; operations received from others refresh the
  views;
- On desktop, `DeviceCommand::InviteDevice` shows a pairing code in
  `LibraryInfoViewModel` and makes the device that uses it a member.
  `OnboardingCommand::JoinLibrary`
  pairs, records the library from the code, and returns: a task of the app's
  runtime then makes the first sync with the inviter (`first_sync`, retried
  until it succeeds) while the device stays in `Onboarding`. Nothing reacts
  per received batch there, since there is no session yet.
  `OnboardingView::joining` reports pairing, sync progress, first-sync completion,
  and opening through `JoiningViewModel`. The library becomes the active one, and
  opens (projections computed, then `App`), once the sync is done and
  `OnboardingCommand::Finish` has been received, in either order; a join
  interrupted before then restarts in onboarding.
  Desktop uses `DeviceCommand::RemoveDevice` to remove a member.
  Mobile shows sync status and uses
  `AppCommand::LeaveLibrary` to leave;
- each member in `LibraryInfoViewModel::devices` carries its sync status
  (`DeviceSyncViewModel`), worked out in `src/devices/sync/status.rs` only,
  page by page from the replicator's `activity()`: a `SyncState`
  (syncing; pairing with its percentage, for a device never synced with;
  the last success, if any; or the error of a sync that reached it) and a
  `Reachability` (heard from in the last two minutes, not heard, or
  reached with a failed sync). Files are downloaded only from reachable
  devices.

## Downloading files

`src/files/downloads.rs`, see [ADR 0005](../../docs/decisions/0005-downloads.md):

- `FileCommand::Download(DownloadScope)` (a track, a selection of tracks,
  the track of a file shown in the downloads, albums, artists, a tag or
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
  open library uses that it has), for as long as the session lives;
  `AppStore` puts downloads in the app's folders and records them in the
  device storage (`tape-storage`), for the device; `MemberSources`, given
  with each request, says which library tickets are asked for and gives
  the open library credential, known peers, removed keys and remembered addresses;
- `AppStore` tells each change of a download (`RowChange`: queued,
  dequeued, began, finished, abandoned) on one broadcast,
  `Device::row_changes`; the open library's cache of the storage
  (`downloading`, `pending_downloads`, `tracks.on_device`) is its session's
  to keep: `open_downloading` subscribes, then sets it from the device
  storage, and `start_marks` writes the changes at most once a second in
  one transaction (`record_download_changes`), setting it from the storage
  again if it missed some;
- after each successful sync round, and when a peer pushes a cover,
  `download_covers` asks for every cover the library's tracks refer to that
  the device storage has no row for, never audio, with `background`
  sources: failures are not shown, the next sync asks again;
- `FileCommand::SetAutoDownloadTag { tag, keep }` chooses a tag to keep on this
  device. `FileCommand::SetAutoDownloadLibrary { keep }` chooses every track
  in the open library instead of tags: a tag changes nothing while it is on,
  and turning it off keeps nothing. The chosen audio is queued
  automatically (`src/files/auto_download.rs`, ADR 0005, "Automatic downloads")
  when the library opens, after a sync round, when other devices change the
  catalog and when the choices or the margin change. Each batch leaves
  `DeviceSettings::auto_download_margin_bytes` of free space.
  `DeviceSettings::auto_downloads` publishes the choice of each library
  (`AutoDownload::All` or `AutoDownload::Tags`, never empty), and
  `DownloadsViewModel::auto_download_stopped` publishes
  the bytes left out for lack of space;
  removing files keeps audio used by any track chosen for automatic download,
  even when that track is outside the removal scope. `RemovalPlan::auto_kept`
  counts the local tracks in scope kept by automatic downloads. The plan counts
  only removable files toward the tracks, bytes and last copies that would be deleted;
- the downloader is the platform's (`tape_downloader::platform`), compiled
  per platform: the app does not choose it.

## Exporting the library

`src/files/export.rs`: `TapeApp::export_library(folder, progress)` copies each track
this device has into `folder` at `Artist/Album/NN Title.ext` (the album
artist, else the first artist; `Unknown Artist`, `Unknown Album` when there is
none; `D-NN` past disc 1). The snapshot carries each track's `TrackArtists`; the
tags written are in the import-export README, names made safe for any file system. The
app snapshots metadata and resolves local files; the platform
importer's batch `export` owns the file layout and copies the stored audio as it is and writes the
library's current fields and available cover into the copy. Each tag
(including an empty tag) becomes `Tag.m3u8` at the root, in the tag's order, with relative
paths. Locally available tag images are exported as `tag_<playlist stem>.jpg`.
The playlist stores the description in `#TAPE-DESCRIPTION:` and the sibling
image filename in `#TAPE-IMAGE:`. Importing the playlist or its folder restores
this metadata to the tag named in the playlist. A standalone `tag_<name>.jpg` uses the name in the filename.
Exporting the library or artists also writes each artist's photos that this device
has into the artist's folder, as stored (not re-encoded): `artist.<ext>` for the default
photo, `banner.<ext>` for the banner. A taken name is reported in `failed`, not numbered.
Importing a folder sets them on the artist whose name gives the folder's name
(`tape_core::import::file_name`), replacing the photo it has; a folder matching no artist,
or several, is a problem of the import. They count in the import's total, not in
`tag_images_imported`.
No file is ever replaced: a name taken gets ` (2)`, ` (3)`... A
folder inside the app's own files is refused. `ExportReport` counts the
copies and playlists and names the tracks whose file is not on this device
(skipped) and those that failed. Desktop only: it needs the importer.

## Arrivals

`src/files/arrivals.rs`, see [ADR 0005](../../docs/decisions/0005-downloads.md),
section 3, "Arrivals": the one place that writes the imported tracks and the
reports of the audio files this device has (`AcquiredFiles`). `Arrivals`
(`AppState::arrivals`) gathers the imported tracks and the files that arrived,
and `Arrivals::write` writes them in one transaction (`record_arrivals`):
when 900 files wait, 128 seconds after the first, or when nothing is left to
import or download. An import writes its own while it runs; the download
marks (`start_marks`) add the files downloaded; `start_arrivals` gathers the
files of tracks other devices register (setting `on_device` from the storage
again if it missed some), catches up with `unreported_blobs` when the library
opens, and writes the rest. Closing the session writes what is left, within
the close deadline. `found_present` marks the files the storage has that the
library did not expect (a download asked for, a deletion that failed). When
nothing is left after files arrived, it asks for a loudness pass
(`Arrivals::measure`).

## Playback

The UI sends `PlaybackCommand::Play { version, order }`, where `version` is the rendered
`CatalogVersion` (ADR 0015) and `order` is `Canonic`, `Random`, or `StartingAt(TrackId)`. If
`version` still matches `CatalogState::version`, the app captures the current view's complete
query before queueing the request; otherwise the command is dropped. The UI supplies no view
state. Canonic starts at the beginning, Random traverses the source with a seeded Feistel
permutation, and StartingAt continues in canonical order with the prefix available as history.
Visible row ranges never restrict playback. Positional tracklist commands carry `TracklistVersion`
and `Seek` carries `PlayerVersion`, checked atomically against `tape-player`.

A plain catalog track click (desktop) or tap (mobile) sends `PlayTrackNow(TrackId)`.
It inserts the local track immediately after the tape head, or starts an empty tape,
and plays it immediately. Existing queued entries stay right after it and no replacement
request opens. The desktop track menu’s Play action uses `StartingAt`.

If upcoming entries remain, Play first publishes a replacement request ID.
Both UIs ask before sending `ConfirmTracklistReplacement`; cancellation changes nothing.
Confirmation consumes that ID once and plays the captured query. A newer request, queue
edit or clear invalidates an older prompt. Tracklist clicks are navigation, never change
the order of the tracklist, and need no confirmation. History alone does not require
confirmation. Clearing the tracklist removes all upcoming entries; clearing Queue removes
only upcoming manually queued entries. Both keep the current track and its position, with
playback continuing uninterrupted.

Each library has a device-local `tracklist.db` alongside its catalog. It stores frozen
source IDs, a single unified sequence with `head` and `queue_end` pointers, edits, repeat
mode, occurrence identities and the position in the current entry. Closing preserves it;
reopening restores it stopped, on that position,
without starting audio or rerunning source queries. Catalog IDs stream into bounded source
batches. Both desktop and mobile tracklists infinite-scroll over the unified tape, loading
bounded windows via `ReadTracklistPage` (`None` follows the head).

`PlayNext(QueueSource)` and `AddToQueue(QueueSource)` accept a track, albums, artists or a tag,
independently of the current view. Albums and artists come one after the other, each in its page's
order (an album: disc/track/title); tags follow title order.
Both use the catalog's ID tie breaker and include only local tracks. PlayNext inserts the whole block immediately after the head, preserving its internal order;
AddToQueue inserts it at `queue_end.max(head + 1)`. Large tags remain on disk too. Queue
commands without a tracklist are dropped and logged.

One `Playback` per open library, for the library's whole life. Command
handlers translate requests and publish confirmation/page changes. One session task
watches the state and publishes the player and tracklist views: the tracklist
only when the version changes, the track's title and cover only when the
current track changes, so a move of the position costs no database read.
Another shows playback problems from the events.

The state carries the position: what it was, when, and whether it moves
(playing and not interrupted). Frontends show it (`Position::now` on
desktop, the same rule from `positionMs`/`positionAtMs`/`positionMoving`
on mobile) and repaint on their own timer while it moves. Nothing ticks in
the app.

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
charging another track's time to the old play. `Missing`, `Failed` and
`Error` write nothing; a task of its own subscribes to the events and
shows them.

Normal library close and app quit close playback, which ends the event stream
for the reader after a final `Status(Stopped)`, then drain queued writes
while the catalog is open, before aborting session tasks. Close and drain
share one three-second deadline; a stuck writer is bounded by it and logged.
The desktop quit hook and app-drop fallback both use this shutdown path; a
process kill still loses unwritten time. Tests cover lost
starts/interruptions, a blocked writer, graceful drains, close while playing,
real catalog writes on close/quit, the timeout, commands ignored after close,
and a dead player replaced on the next play.

Shutdown runs once per session. Every concurrent close waits for that same
drain-then-abort operation. Closing is permanent, so stale clones and late
system controls cannot restart playback. A cancelled writer completion is
logged as failure.

## Metadata and library care

Tags expose an optional description and the local artwork of their image in
`TagViewModel`. Every tag has an image: creating a tag generates a picture with `tape-generative-art` (`files/images.rs`
`generate`: random family and seed, a 512 px PNG), places it like a chosen
cover, and `RegisterTag` carries it. `artwork` is `None` only while the file
is not on this device yet.
`TagCommand::SetDescription` collapses whitespace, trims, clears empty text,
and rejects more than 240 Unicode characters. `SetImage(Some(path))` places a
cover as `prepare_cover` does; `SetImage(None)` places a new generated
picture. An image is never cleared. Unchanged values write no operation. An
import creates a new tag with its own picture when it has one, else a
generated one. Tag images participate in the same downloads and thumbnails as
track covers. `RemoveTracksFromTag` takes tracks out of a tag in one write; they stay
in the library.

A chosen or generated picture (a track's cover, a tag's image) is checked or
drawn, and copied, by `files/images.rs`, not by the importer: every device can
set one, including a phone, which has no importer.

`TapeApp::track_details` reads all editable fields and local artwork for the desktop
editor. `album_track_order_details` loads an album's tracks for the track-order screen.
`edit_tracks` applies an optimistic, atomic patch through the catalog; any
conflict rejects the entire patch. A track's artists are one field, `TrackField::Artists`,
whose value is the whole `TrackArtists` list ([ADR 0017](../../docs/decisions/0017-track-artists.md)).
`rename_artist(from, to)` renames an artist in every track list and album artist at once
(`Catalog::rename_artist`), with no patch to check. `prepare_cover` validates and places artwork
before a patch refers to its blob. These methods run on the application runtime.
`scan_library` performs local read-only checks, one module of `care` each; findings
carry reasons and an optional `Fix`: optimistic patches (title fields and cleanup,
similar spellings, artist sort names, joined artists split into several, title guests moved
to the artists) and, where the user can correct the value, a
`FixInput` (sort name, spelling, album, year, album artist). A name checked is any
artist of a track or its album artist; the similar-names and sort-name fixes rewrite
the track's whole artist list, which `FixInput::artists_value` builds from the typed
text (`ArtistText`). Duplicates compare the artists as the text `TrackArtists::display`
gives. `artist_credit_details` loads the tracks that name an artist in any slot and the
tracks with it as album artist, for the artist editor. Duplicate
detection never removes anything.

A track shown alone (player, tracklist, search hit) carries its artists as one text
(`TrackArtists::display`) and as `Vec<ArtistLink>`, one page per artist; a row of a track
list shows the album credit (the album artist, else the first artist) and also carries the
`ArtistLink`s of the track.

The desktop enables the `online-lookup` feature for `search_cover_previews`,
`download_cover`, `search_album_years`, and `search_album_tracklists` (with local
tracklist matching and edition disambiguation in `care::track_order`): explicit album
searches through `tape-lookup`, cached and throttled independently of peer sync. Mobile
builds omit it, and with it these methods and lookup types. See ADR 0011 for provider
policy and current limits.

Local M3U/M3U8 imports arrive through the optional importer's `scan` plan.
Audio is imported first, then playlists create/reuse tags and resolve both new
and cached source files into ordered membership (ADR 0006).

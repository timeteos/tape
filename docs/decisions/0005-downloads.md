# 0005. Downloading files from other devices

- Status: Accepted; desktop, Android and iOS implemented (mobile uses UniFFI).
  iOS uses a background URLSession host through UniFFI. Per-row and
  per-collection state, scoped cancel and removal (2026-11-11): backend,
  desktop and mobile UI done (mobile checked on Android only).
  Not implemented: `DeleteFiles` does not hold the player's command guard
  (Consequences, step 2); it reads the track playing once, before deleting
- Date: 2026-11-04, revised 2026-11-11

## Context

Syncing ([0004](0004-network-and-pairing.md)) brings every device the whole
library, but not the audio files: a device that joined sees all the tracks
and can play none. Files are large (5 to 50 MB a track), identified by the
BLAKE3 hash of their content (`BlobId`), and stored once per device
whatever the number of libraries using them ([0003](0003-device-storage.md)).

Mobile systems suspend apps in the background, and their sockets with
them. A long download (an album, a whole library) must be handed to the
system's background service (WorkManager on Android, background
`URLSession` on iOS): the app gives it a list of jobs, the system runs
them, maybe after the app was killed, and the app learns the outcome
later, maybe at its next start.

So the design follows the most constrained platform: **every platform,
desktop included, hands jobs to a `Downloader` and is told when they
end.** The desktop downloader is a plain one we write, that dies with the
process; the mobile ones call the system's services. The app sees one
trait and does not know which.

Decided with the user:

- **On demand only**, in batches: a track, an album, a tag, or the whole
  library. Automatic downloads cover tracks the user chooses to keep on this
  device, whether by tag or by selecting Whole library (section 4), and covers.
  **Every cover the library's database refers to must be on every
  device**, always, whatever the user downloaded; after each sync a device
  fetches the covers it lacks (section 4, "Covers").
- **No streaming playback**: a track plays from a file on disk or not at
  all. On a local network a whole file arrives in a second or two.
- **No resuming.** A download that fails is deleted and done again from
  the start.
- **Progress is optional**: a mobile system may show it in its own live
  notification; then the Rust side reports nothing more than files done.
- **No protection against a device impersonating a peer** on the local
  network (section 6): not worth it for this app, for now.
- **Files belong to the device, not to a library**: one table, `storage`,
  in the device database, says for each blob where its file is and in
  what state. A file that disappeared is marked `missing`, not forgotten,
  so that the UI can tell the user, and nothing is done about it by
  itself.

## Decision

### 1. Where the code lives

```text
crates/net/downloader/   tape-downloader   the Downloader trait, one implementation per platform
crates/net/transfer/     tape-transfer     the common part: tickets (both sides), peers in turn, checking, the batch's state
crates/net/network/      tape-network      the transport: routes /t/<token>/<blob> to tape-transfer
crates/data/storage/     tape-storage      the storage table, in the device database
crates/data/catalog/     tape-catalog      which blobs a track, an album, a tag, the library need; their counts
crates/app/src/files/downloads.rs          wiring, the downloads' view model, Download / CancelDownloads, the plans
crates/app/src/files/cleanup.rs            DeleteFiles
```

The catalog says what a library needs, the storage what the device has,
`tape-transfer` gets the difference, and only `tape-downloader` differs
per platform. `tape-transfer` owns the ticket protocol like
`tape-replication` owns its own: its messages travel through the `Network`
trait, and the network only hands the `/t/` requests to it. It reaches
the catalog and the storage through traits the app implements
([0002](0002-crate-layout.md), rule 2).

### 2. The downloader: one folder, one trait, compiled per platform

```text
crates/net/downloader/          tape-downloader
  src/lib.rs                      the trait Downloader; Job, Event, Progress
  src/desktop.rs                  HTTPS client; desktop and Android missing-host fallback
  src/mobile.rs                   opt-in UniFFI: DownloaderHost, NativeDownloader, jobs and outcomes
  android/                        Kotlin worker, persisted jobs and outcomes; Expo package
  ios/                            Swift background URLSession host and Expo subscriber
```

`tape_downloader::platform(events)` returns the implementation of the platform
it is compiled for; the app only holds an `Arc<dyn Downloader>`. The trait
exists for that and for tests (a fake downloader). The Kotlin worker and
the Swift session delegate live in the crate's folder too, in `android/`
and `ios/`, next to their Rust side ([0002](0002-crate-layout.md),
rule 9). Android selects `NativeDownloader`; the bridge installs its Kotlin
host before opening the Rust app. iOS installs its Swift host before opening
Rust too. Its persistent background URLSession continues transfers outside the
foreground and reconnects through an Expo AppDelegate subscriber. A JSON journal
keeps jobs and outcomes until Rust accepts them. Completed files are checked for
HTTP status and size before moving from the system temporary location; transfer
still verifies their hashes. Failed/cancelled files are removed. One Live Activity
shows the batch's aggregate progress (WidgetKit extension added by an Expo
plugin); without it, one optional local completion notification covers the
batch, and its permission is requested on the first download. Force-quitting the app
cancels background transfers under iOS policy; device scheduling and LAN access
remain system controlled.
The iOS journal state machine has running and terminal attempts and returns effects
for task creation/resume/cancel, file deletion/move, persistence, delivery and rejection.
All decisions and destination moves execute on one serial queue. A task is created
suspended, tagged with its attempt UUID, recorded as running, then resumed. A failed
save cancels it and returns a per-job failure. Terminal attempts can be replaced
atomically even while acknowledgement removal is unsaved; no submit is silently
ignored. Old or unreadable journals are logged and discarded, without migration.
After session recreation and getAllTasks, untracked tasks are cancelled. A running
entry without a task makes `active()` unknown for a 10-second queued-callback grace
period, then fails with "interrupted" unless a real callback settled it first.
Cancel immediately makes an attempt terminal with Failed("cancelled"), cancels a
known task, deletes its destination, attempts persistence and delivers to Rust.
Removal errors except not-found are logged without delaying the cancelled outcome.
It never waits for URLSession callbacks or acknowledgement persistence. Late
callbacks for cancelled/unknown attempts only discard temporary files; no later
write can reach the destination. Failed saves do not prevent in-memory delivery
once Rust accepts the event. Persistence and unavailable receivers retry on callbacks,
host operations and a one-second timer; replay after process death is at least once.
Transfer tolerates terminal events for untracked blobs by settling any remaining
in-progress row from its file, or ignoring the event when no row remains.
Background URLSession follows redirects automatically without invoking the
redirection delegate. The host rejects a final response whose scheme, host,
effective port or path differs from the requested URL, before accepting its
file and again at completion. This cannot prevent sending a ticket on a redirect;
`tape-transfer`'s blob hash check remains the content guarantee.
If the iOS host cannot attach, downloads report an unavailable-host failure;
there is no silent foreground fallback on iOS.

Android uses WorkManager 2.12.0 with one work per blob, tagged with its blob
id. Submit skips a blob that already has an unfinished work, so submitting an
active blob again does not replace its job or destination; it enqueues the
rest of the batch in one call (one transaction and one reschedule; enqueuing
1,000 works one by one took nearly three minutes on a Galaxy S9, and Rust waits
for submit).
Requests require a connected network. A foreground `CoroutineWorker` streams
over HTTPS/HTTP 1.1 with a per-client certificate and hostname verifier (section
6); redirects are refused. It reports bytes to WorkManager (every 250 ms at
most) and a progress notification, with the `dataSync` foreground service type
and permissions. While Rust is attached, a WorkManager observer passes each
running work's bytes to `downloader_progress`.

UniFFI submit, attach, `active()`, `cancel()` and detach wait on their calling
background thread (never the main thread; Kotlin asserts that) until the
control executor has done the work. Submit returns once WorkManager has
recorded each job; a job it could not record is returned to Rust, which sends
its `Failed`. A submit or cancel that never reaches WorkManager likewise ends
in synthesized `Failed` events (for a cancel, `cancelled`). `active()` reports
`None` (unknown) when the platform cannot be asked or a work lacks its blob
tag, and step 6 then settles nothing. Cancellation waits for file IO to stop,
deletes the file, and sends `Failed` before returning. The worker checks
persisted cancellation before opening the destination, so a cancelled worker
that starts late cannot recreate it. Size underflow or overflow, HTTP errors
and IO errors fail the work and remove its file. If the Kotlin host is not
installed or cannot be attached, `platform()` falls back to the desktop
downloader (foreground only) and logs why.

A tagged WorkManager observer sends terminal outcomes when the Rust receiver is
attached, including work that ended while the app was absent. Delivered work ids
are acknowledged on disk before another attempt can be enqueued. Terminal jobs
are pruned after delivery; pruning waits if another feature has retained terminal
work, since WorkManager's prune operation is global. A crash between delivery and
acknowledgement can replay an event: delivery is at least once, and section 4,
step 6 settles by the file. The observer and workers do not call into the transfer
engine; native callbacks only push into its event channel.

```rust
pub struct Job {
    pub id: BlobId,
    pub url: String,           // a ticket URL (section 5)
    pub destination: PathBuf,  // the final path of the file, in the app's folders
    pub size: u64,             // a downloader that can stops beyond it
}

pub enum Event {
    Finished(BlobId),
    Failed { id: BlobId, failure: Failure },
}

/// Whose side failed: section 4 acts on it.
pub enum Failure {
    Cancelled,
    /// Unreachable, timeout, HTTP status, wrong size, TLS.
    Peer(String),
    /// This device cannot create or write the file.
    Local(String),
    /// This device's disk is full.
    NoSpace,
}

/// Every job has one outcome, sent to the channel given to `platform(events)`:
/// even after an app restart, even if cancelled. Mobile may replay an outcome
/// after a crash during delivery; settlement by file makes duplicates harmless.
pub trait Downloader: Send + Sync {
    /// Hand jobs over, not waiting for completion. Returns once the platform
    /// has recorded every accepted job (Android: in WorkManager); a job it
    /// could not record ends with `Failed`. Never blocks the main thread.
    /// A job for a file already being downloaded is ignored.
    fn submit(&self, jobs: Vec<Job>);
    /// Stop jobs; their files are deleted, and their `Failed` events are
    /// sent before this returns (a job is named by its file: a later job
    /// for the same file must not be mistaken for it).
    fn cancel(&self, ids: &[BlobId]);
    /// The jobs this downloader still runs (on desktop, after a restart:
    /// none). `None` means unknown: settle nothing from it.
    fn active(&self) -> Option<Vec<BlobId>>;
    /// Bytes received by each running job, every 250 ms per job at most:
    /// a lossy watch of the latest counts.
    fn progress(&self) -> Option<watch::Receiver<Progress>> { None }
}

pub fn platform(events: EventSender) -> Arc<dyn Downloader>;
```

A downloader carries bytes and nothing else: it does not check files, pick
peers or retry. A failed job deletes what it wrote. The desktop one runs 3
jobs at a time.

**Whose side failed.** Each implementation sorts its errors into a
`Failure`. Desktop: a stop is `Cancelled`; creating the folder or the file,
writing or flushing it is `Local`, or `NoSpace` when the error is
`StorageFull` or `QuotaExceeded` (ENOSPC, EDQUOT); everything else (the URL,
connecting, TLS, HTTP, a size above or below the job's) is `Peer`. The hosts
send the same four as UniFFI `DownloadOutcome.kind`
(`DownloadFailureKind`): Android marks every error of the destination's
stream as the device's and tells a full disk by its errno (ENOSPC, EDQUOT)
or message (ENOSPC, "No space left", EDQUOT, "quota exceeded"), a
cancelled work is `Cancelled`, a job WorkManager could not record is
`Local`; iOS keeps the kind in its journal entry (absent in older entries:
the peer's), sorts a file error (reading the downloaded file, moving it
into the destination) by `NSFileWriteOutOfSpaceError` or POSIX
ENOSPC/EDQUOT as `NoSpace`, else `Local`, and a URLSession error by its
file codes (`NSURLErrorCannotWriteToFile` and the like) as the device's,
the rest as the peer's. On both, a job whose URL is not https is refused
as the peer's: the URL is its address and ticket.

**Bytes.** Desktop sends its own. The hosts call the UniFFI export
`downloader_progress(token, id, bytes)` while attached, every 250 ms per job
at most (Android: a WorkManager observer of the workers' progress; iOS:
`didWriteData`); it feeds the `NativeDownloader`'s watch, and an outcome
removes the job from it.

### 3. The device storage: the `storage` table

The device database is renamed `device.db` (from `config.db`). It holds:

```sql
CREATE TABLE storage (
    blob_id TEXT PRIMARY KEY,
    path    TEXT NOT NULL,
    status  TEXT NOT NULL,  -- present | downloading | missing
    size    INTEGER NOT NULL,
    width   INTEGER,        -- pixels, for an image file only
    height  INTEGER
);
```

- **`present`**: the file is at `path`, checked.
- **`downloading`**: a job was handed to the downloader; `path` is where
  the file is being written, and is not to be read. These rows are the
  persisted queue: they are what is in progress, even after a restart.
- **`missing`**: the file was here and is not any more (deleted, moved, a
  disk unplugged; the app is not alone on the disk). Set whenever the app
  looks for a `present` file and does not find it: playing, sending it to
  a peer, listing what to download. The UI shows these tracks as a
  problem, and that is all: a `missing` file leads to no automatic action.
  Downloads skip it (an album or the library asked for again does not
  bring it back). Its row changes only when:
  - the file is found again at its place (a disk plugged back): it is
    hashed before it is `present` again, since the app does not trust a
    file it lost sight of;
  - the user imports the file again: its copy is put back in place,
    `present` ([0006](0006-importing-files.md), section 4);
  - the user downloads that track alone (`Download(Track)`, a click on
    its row): unless the file is back at its place, the row is removed
    (`Storage::forget_missing`, only a `missing` row) and the file is
    downloaded like one never seen.
- **`size`**: checked before the hash, which is slower.
- **`width`, `height`**: the pixel size of an image file, null for audio.
  The device reads it from the image's header when it stores the file
  (import, or the download's verification), in the update that makes the
  row `present`, so that views know an image's format before drawing it.
  It describes the blob's content: no status change touches it, and it is
  not replicated.

Every file is in the app's folders ([0006](0006-importing-files.md)).
One row per blob: a file the device already has is neither downloaded
nor copied again at import. No blob, no row: a file never seen on this
device has no row. Thumbnails are not in the table; they are made from the cover and named by its hash.

**No reference count.** Which libraries use a file is not stored: it is
asked of the libraries (every library database of the device) when a file
might be deleted. That is slower than reading a counter, but deleting is
rare, and a counter kept next to the libraries would drift: a library
starts using a file through sync without importing or downloading it.

The catalog says which blobs a track, an album or a tag needs
(`Catalog::files`). It also holds what devices reported having
(`AcquiredFiles` and `ReleasedFiles`, [0001](0001-operation-log-and-replication.md),
section 4): reports, never read to play or send a file.

**The "on this device" filter.** `CatalogRequest.local_only` lists tracks
whose file is on this device (`tracks.on_device`) and All Music albums and
artists with at least one such track. On tag views it narrows the matching
tracks. Album and artist detail pages include remote tracks so their files
can be downloaded.

**The library's cache of the storage.** Counting a collection's files on
the device or being downloaded needs `storage` joined with the library's
tracks, two databases. So the library database holds a cache of the
storage, which is neither the log nor its projection, and which a rebuild
leaves alone:

```sql
CREATE TABLE downloading (blob_id TEXT PRIMARY KEY);        -- storage rows downloading
CREATE TABLE pending_downloads (blob_id TEXT PRIMARY KEY);  -- queued, not begun
-- tracks.on_device INTEGER 0/1: the storage has the track's file, present
```

The cache is the open library's session's to keep; the store, which is
the device's, knows no library. It tells each change of a download on one
broadcast: `Queued` and `Dequeued` (the queue), `Began` (the row claimed),
`Finished` (the file taken in), `Abandoned` (the row gone without it). The
open library listens:

```mermaid
sequenceDiagram
    participant E as Engine
    participant S as AppStore (device)
    participant M as Session marks task
    participant L as library cache
    Note over M: library opens
    M->>S: subscribe to changes
    M->>L: reconcile from storage and queue
    E->>S: queue / begin / finish / abandon
    S->>M: changes
    Note over M: gathered for up to 1 s
    M->>L: record_download_changes (one transaction)
    M->>M: the views are read again
    Note over M: lagged: reconcile from storage again
```

- When a library opens (before its first view): it subscribes to the
  changes, then `downloading` and `pending_downloads` are filled from the
  `storage` rows and the queue, and `on_device` set from the `present`
  rows. That covers a kill, a library closed while another one downloaded,
  a rebuild, and a library copied from another device.
- While it is open: a session task gathers the changes, the last of each
  kind for each file, and writes them at most once a second, in one
  transaction (`Catalog::record_download_changes`): the queue, the
  downloads begun and ended, and `on_device` for the files finished that
  `storage` says are `present`. Then it has the views read again, and
  those files join the arrivals (below). If it missed changes (the
  broadcast lagged), it reconciles from `storage` again, the files on the
  device and not reported join the arrivals, and it goes on.
- Only the open library's cache is kept; the others are reconciled when
  they open. `storage` stays the truth.

Subscribing before the fill means no change is lost between the read of
`storage` and the first change applied; a change the fill already shows
is applied again, to no effect. A write that fails (a database error) is
only logged: the blob stays wrong until its next change or the next
opening. Rare: accepted.

**Arrivals.** A file that arrives (imported, downloaded, or found already
here) is shown on this device at once, as above. Telling the other devices
(`AcquiredFiles`) waits: the session's arrivals (`files/arrivals.rs`) gather
the files, and the tracks of an import, and write them in one transaction
(`Catalog::record_arrivals`): the imported tracks' `RegisterTrack`, one
`AcquiredFiles` per 900 files the device has and has not reported, and
`on_device` for them.

```mermaid
flowchart LR
    I[import: track + file placed] --> A[(arrivals)]
    D[download marks:<br/>files finished] --> A
    F[found here: download asked,<br/>another device's track,<br/>a failed deletion, opening] --> A
    A -->|900 files, 128 s after the first,<br/>or nothing left to import or download| W[one transaction:<br/>RegisterTrack + AcquiredFiles + on_device]
    W -->|nothing left| L[loudness pass, 0007]
```

- An import writes its own arrivals while it runs, when they are due, and
  holds the files it placed (`Device::unused_files`) until then: no deletion
  sees as unused a file whose track is not written. The session's task
  writes the others, and what is left when the import ends.
- What is written is checked against `storage` first: a file deleted
  meanwhile is not reported. A deletion takes its files out of the arrivals
  once it has released them.
- The files of tracks other devices register are found here from the
  catalog's commits. If the session's task misses commits (the broadcast
  lagged), it sets `on_device` from `storage` again, and the files on the
  device and not reported join the arrivals.
- When nothing is left to import or download after files arrived, the
  loudness of what has none is measured ([0007](0007-playback.md)).
- Closing the library or quitting writes the arrivals first, within the
  close deadline ([0001](0001-operation-log-and-replication.md),
  `RecordPlay`, which shares it).
- A crash loses the arrivals not written: the imported files stay `present`
  without a track (the next import of the same files adds them; an unused
  file is deleted by the usual checks), and the downloaded ones are on the
  device unreported, which the next opening catches up.

### 4. Downloading: the common part

In `tape-transfer`, the same on every platform, around the `Downloader`:

1. **Asked** for a track, an album, an artist, a tag, the library: the
   catalog lists the blobs, with their kind (audio, cover) and size; the
   storage keeps those neither `present` nor already `downloading` (one
   job per blob on the device, whoever asked). Those already `present` are
   reported ([0001](0001-operation-log-and-replication.md),
   `AcquiredFiles`). The app refuses the request, with nothing queued, when
   the audio bytes neither here nor coming exceed the free space of the
   folder files go to (section 4, "Commands and plans"). A file asked for
   again leaves this session's failures.
2. **Tickets**: each request comes with its sources (`Sources`: a library
   id, its members, their addresses), which each file it queues keeps. The
   first member of a file's sources is asked, over the authenticated
   connection, for a ticket for all the files of that library it is to be
   asked for (section 5). It answers which it has, with their extension.
3. **Submit**: each file the member has is recorded `downloading` first,
   then handed over as a job, written directly to its final path
   (`<storage>/<kind>/<hash>.<ext>`).
4. **Finished**: the file's size and BLAKE3 hash are checked; it becomes
   `present` (thumbnails for a cover). A file that does not match is
   deleted and counts as failed. The open session is told, to report it
   ([0001](0001-operation-log-and-replication.md), `AcquiredFiles`).
5. **Failed**: the file and its row go (`abandon`) whatever the failure;
   what comes next depends on whose side failed (section 2):

   | Failure | Next member? | `member_failed`? | Shown |
   |---|---|---|---|
   | `Peer`, a ticket refused or not answered, a wrong file | yes, once each | yes (not for a wrong file) | a failure when none is left |
   | the member does not have it | yes, once each | no | a failure when none is left |
   | `Local` (or the store cannot take the file in) | no | no | a failure at once |
   | `NoSpace` | no | no | `paused` (below) |
   | `Cancelled` (by the system, not by `cancel`) | no | no | nothing; it leaves the queue |

   Nothing is retried on its own after a failure: the user asks again
   (covers are asked again by the next sync, "Covers" below; their
   failures are not shown).
   `member_failed` makes the app start a sync at once, so that the UI
   learns the member is gone
   ([0001](0001-operation-log-and-replication.md), "Who starts a sync").
   **A full disk** pauses: every running job is cancelled (its file and
   row go when it ends) and goes back to waiting, without counting a
   member as tried; nothing more is handed over, and ticket answers that
   arrive put their files back to waiting. The queue stays, `paused` says
   why, and the next request that queues a file (any scope) resumes it; a
   request that queues nothing new leaves it paused. A file found running
   at start (item 6) has no kind to ask again with: it leaves the queue.
6. **At start**, and whenever the downloader's events were missed: every
   `downloading` row the downloader no longer runs (`active()`) is settled
   by its file: there and matching its size and hash, it becomes
   `present`; otherwise the file is deleted and the row removed. If
   `active()` is unknown (`None`), nothing is settled: the rows wait for
   the next start or for each job's own event. Events only make this
   quicker: the file itself is the truth, so a crash between an event and
   its row, or a job ending between `active()` and the check, loses
   nothing.

**Covers.** The rule: every cover the catalog refers to (any track's
`cover_blob_id`, so every album's and every disc's, and any tag's
`image_blob_id`) is downloaded on every
device of the library, without being asked, and kept there. Covers are
small, and without them the album grid of a device that joined, or that
missed an edit, stays empty; a cover set on one device must appear on the
others. So a device fetches covers by itself: covers only, never audio.
The rule is reached eventually, not kept at every instant: a cover whose
image no reachable member has waits for the next sync.
After every round of the sync loop in which a sync succeeded (`sync_with`
pulls the member's whole log before it returns, so the catalog lists the
covers), it reconciles: every cover a track or a tag refers to
(`Catalog::covers`, one row per blob, so a disc's own cover is included)
whose original file is absent is requested in one batch. Confirmed missing
artwork rows are forgotten before requesting, so deleted cover files are restored too. A
cover received between rounds (pushed by a peer) is requested at once the
same way. Nothing is persisted: the catalog and the storage are the
state, so whatever was missed (an edit received while the app was closed,
a download cut by a quit, the only member with the image offline, an
earlier failure) is caught at the next sync. Covers are the exception to item 3: a `missing` cover is restored automatically;
missing audio still requires a user action.
The batch skips files already queued or downloading (`request`), so the
rounds and the pushed covers never download a file twice. A round started
by `member_failed` does not reconcile: it would ask again, at once, for
what just failed. These requests are not a user command: no "Nothing to
download" message, and their sources say `background()`, so a failure
leaves the queue without being kept in the failures (no row, no
notification); the next sync asks again.

**Automatic downloads.** Per library, the user picks tags
(`FileCommand::SetAutoDownloadTag`) or turns on Whole library
(`FileCommand::SetAutoDownloadLibrary`). Whole library keeps every track,
including untagged tracks and new additions. Otherwise, a track carrying
any chosen tag is kept, including tracks tagged later on another device.
The two exclude each other (`AutoDownload::All` or `AutoDownload::Tags`):
while Whole library is on, choosing a tag changes nothing, and turning it
off keeps nothing until tags are chosen again. The choices are
stored by library id in this device's settings
([0013](0013-device-settings.md)) and never replicated. Automatic downloads
only add files. Changing a choice, untagging a track or deleting a tag removes
nothing. A session task runs them
(`files/auto_download.rs`):

- a run is asked for when the library opens, when the choices or the margin change,
  after each sync round that succeeded, and when other devices' operations
  arrive. One flag holds the asks: those made while a run waits or runs make one
  more run, not several. Nothing is persisted: the catalog and the storage are
  the state, so a run starts from what is missing.
- a run waits for the downloads' queue to be empty. A paused queue (a full
  disk) is not empty, so it is never resumed or added to, and a user's long
  batch is not mixed with automatic downloads. Then one query
  (`Catalog::audio_to_download`: the distinct audio blobs of the wanted tracks,
  `on_device = 0`, not in `downloading`, by blob)
  gives the candidates, which are queued as `background` sources (a failure
  is not shown; the next run asks again, and `missing` audio is left to the
  user as for any request). The engine checks that it is still idle when it
  admits the batch. If a manual batch entered first, the run waits and
  recomputes before trying again.
- the margin: files are taken in order while the disk's free space, less
  `DeviceSettings::auto_download_margin_bytes`, holds them (5 GB by default;
  a disk whose space cannot be read has no limit). The files that did not fit
  are skipped, and their bytes published
  (`DownloadsViewModel::auto_download_stopped`) until a run fits them all,
  which the next ask (a freed disk, a lower margin) does by itself. A manual
  `Download` keeps its own rule, a refusal when the batch does not fit.
- removing files keeps audio used by tracks chosen for automatic download,
  including audio shared with a track outside the removal scope. The command
  reads the current choice when it runs. The confirmation counts the local
  tracks kept by automatic downloads (`RemovalPlan::auto_kept`).
  Its removal count, bytes and last-copy warning cover only files eligible for
  deletion.

Writing directly to the final path needs no rename: the row's status, not
the file's name, says whether it can be read. The extension a peer sends
is used only if it is short, lowercase letters and digits; otherwise the
file has none.

**Cancelling.** `cancel(blobs)` takes these files out of the queue; those
running are cancelled in the downloader and kept aside until their event
comes, then their file and row go (`abandon`), whatever the event says. It
returns once the engine has done so: none of these files becomes `present`
after that. A file asked for again before its cancelled job has ended waits
for that end. `cancel_all` does the same for the whole queue. A pause ends
when the queue is empty.

**Where each piece of state lives.** The databases hold the state; memory
holds only what a dead process loses anyway:

| State | Where | After a kill |
|---|---|---|
| A file present, downloading, missing | `device.db` `storage` (section 3) | kept |
| A track's file on this device | library `tracks.on_device` (cache of `storage`) | set again at open |
| Files arrived, not reported yet | the session's arrivals, memory | caught up at open (imports: section 3, "Arrivals") |
| A file being downloaded, for the open library | library `downloading` (section 3) | filled again at open |
| A collection's counts and bytes | SQL over `tracks` and `downloading` | derived |
| Whole library, tag choices and free-space margin | `device.db` device settings ([0013](0013-device-settings.md)) | kept |
| Bytes received by the running files | the engine, memory | start at 0 when jobs restart |
| This session's failures, `done` counters, `paused` | the engine, memory | empty |

The engine publishes a `watch<DownloadState>`, small whatever the queue's
size:

```rust
pub struct DownloadState {
    /// Bumped when a row changes in the store (begin, finish, abandon) or
    /// the failures change: the app reads its views again.
    pub generation: u64,
    /// Queued, waiting for a ticket or running; and their bytes.
    pub remaining: usize,
    pub remaining_bytes: u64,
    /// Done since the queue was last empty.
    pub done: usize,
    pub done_bytes: u64,
    /// The running files: (bytes received, size). A handful.
    pub running: HashMap<BlobId, (u64, u64)>,
    /// This session's failures, the latest last, at most 20.
    pub failures: Vec<FailedFile>, // { blob, reason }
    pub paused: Option<String>,
    /// Covers queued or running, and done since none remained: counted
    /// apart from the audio files above.
    pub covers_remaining: usize,
    pub covers_done: usize,
}
```

Its counters change as each file changes phase (queued, running, done,
failed, cancelled), never counted again from the queue, so publishing costs
O(running + failures). The waiting files are kept in a list of their own,
so asking tickets walks them only. `clear_failures` empties the failures
(the user saw them).

**How the views follow.**

```mermaid
sequenceDiagram
    participant D as Downloader
    participant E as Engine
    participant S as storage + downloading
    participant A as App loop
    participant U as UI
    D->>E: Event, Progress (bytes, lossy)
    E->>S: begin / finish / abandon
    E->>A: watch DownloadState
    A->>A: at most every 250 ms
    A->>U: DownloadsViewModel
    alt generation changed
        A->>A: files_changed (at most once a second)
        A->>U: rows, collections, tags, library counts
    end
    U->>U: a running row's ring from DownloadsViewModel.running
```

The app's loop wakes on the watch, publishes the downloads' view model,
then sleeps 250 ms: changes meanwhile are coalesced by the watch. When the
generation changed, it calls `files_changed`, which runs the visible
queries again: the page of rows, the visible collections' counts, the tags'
and the library's, and the listing's totals (from `on_device` in SQL, not
from the device storage file by file). The views follow files changing at
most once a second (`projection.rs`); other changes are shown at once. The
marks task's own write (section 3) shows a finished file on this device.
The cost is that of the screen, not of the queue.

**What the UI reads.**

- Each track row has `blob` and `file: FileStatus`: `Local(path)`;
  `Downloading` (the row says `downloading`: the ring's bytes are in
  `DownloadsViewModel::running` by blob, so rows are not published per
  byte; no entry draws a queued file); `Failed(reason)` (this session's
  failures); `Missing`; `Remote` (whether a member can provide it is the
  UI's to tell, from the devices).
- Albums (rows and page), artists (rows and page), tags, and the library
  (`TagsViewModel::library_files`) have `CollectionFiles { tracks, local,
  downloading, bytes, local_bytes }`, from one `GROUP BY` query over the
  visible ids, `downloading` joined. Counted per track. The UI shows none,
  some or all from the counts, and while `downloading > 0` a ring at
  `local_bytes / bytes`: it moves per file, not per byte (a track's ring
  moves per byte, from `running`).
- `DownloadsViewModel`: the audio downloads in full, the covers only
  counted (`covers_remaining`, `covers_done`: no bytes, failure entries or
  OS download notifications for them, while they still bump `generation` on
  completion so views reload artwork). `active` (audio files or covers
  remain, or failures not dismissed), `remaining`, `remaining_bytes`, `done`,
  `done_bytes`, `running` (blob, received, size: the rows' rings), `failures`
  (blob, reason, device names for peer ids), `paused`, and `message` (the
  last request's or removal's outcome). The overview is a small popover
  under the top bar's button: one bar for the tracks and one for the covers,
  each while some remain, the failures counted in one line (retried all at
  once), and cancelling everything. It lists no file: each track's row shows
  its own.

**Commands and plans.**

- `Download(scope)`, scope a track, a selection of tracks, files (the
  tracks whose audio they are: the failed downloads, retried from the
  overview), an album, an artist, a tag or the library (item 1).
- `CancelDownloads(scope)`: `cancel` of the scope's files (audio and
  covers). `CancelAllDownloads`: `cancel_all` (automatic downloads and
  covers are asked for again after the next sync). `ClearDownloadFailures`.
- `DeleteFiles(scope)` (Consequences).
- `SetAutoDownloadLibrary { keep }` and `SetAutoDownloadTag { tag, keep }` update
  the automatic download choices for the open library on this device.
- Read only, for labels and confirmations:
  `TapeApp::plan_download(scope) -> { tracks, bytes, free_bytes }`, the
  tracks whose file is neither reported here nor being downloaded, and the
  space left (`fs4::available_space` of the nearest existing folder of the
  audio path; `None` if it cannot be read);
  `TapeApp::plan_removal(scope) -> { scope_tracks, tracks, bytes, last_copies,
  auto_kept, playing }` uses SQL aggregates over the catalog. It counts all
  scoped tracks for desktop track deletion and local tracks for file removal.
  The mobile bridge exposes the file-removal counts. Bytes are summed once per
  blob, and last copies are counted per track with no reported copy on another
  current member. Audio used by any track chosen for automatic download
  is excluded from removal counts and contributes to
  `auto_kept`. The playing track's audio
  is also excluded and the plan identifies the playing track if its audio
  is local and in scope. The command checks other libraries on the device
  and file paths at deletion time.

### 5. The protocol: tickets

A platform downloader does not implement our application authentication, so every
download, desktop included, goes through a ticket: one way to download,
and what the desktop tests is what mobile uses.

- **`POST /p/tape.tickets/0`**, on the authenticated sync connection (a
  trusted member): a library id and a list of blobs. The answer: a token
  (256 random bits), and for each blob the device has *and that library
  uses*, its extension: a member of one library gets nothing of another
  library's files, although the files are stored per device. A ticket
  lives 6 hours, in memory only (a restart of the server voids it).
- **`GET /t/<token>/<blob>`**: the file, if the ticket covers it, its
  requester is still trusted, and the file is still `present`: checked at
  every request, not only when the ticket was made. On the
  same port, over TLS and HTTP/1.1: the token is the authorization.
  ALPN restricts HTTP/1.1 to this route; the sync routes
  require the application proofs specified in [0004](0004-network-and-pairing.md).
  TLS certificates are fresh per connection and expose no permanent key.
  Since anyone may open such a
  connection, they are kept cheap: HTTP/1.1 (every platform downloader
  speaks it), reusable connections with a deadline for each request's headers,
  a file dropped when
  the downloader stops reading, and a few at once.
- The URL holds the peer's address at the time of the ticket. If it
  changes, or the ticket expires before a mobile system runs the job, the
  job fails and the next member is asked (step 5 of section 4).

### 6. Not protected: a device impersonating a peer

The downloader accepts any server certificate. A machine that answers at
a peer's address (the router gave its IP to another device, or someone on
the Wi-Fi intercepts the traffic) can:

- **not** make us keep a wrong file: every file is checked against its
  hash;
- read the token, and download the ticket's files from the real peer
  until it expires;
- see which files we download.

Pinning the certificate to the permanent peer key cannot fix this under
the current protocol: certificates are fresh for each connection and contain
no device identity ([0004](0004-network-and-pairing.md)). Protecting tickets
against an active intermediary would require a different download authentication
mechanism compatible with platform background downloaders. None is implemented.

## Alternatives considered

- **Downloading everything by default.** Files are large, so keeping the whole
  library requires turning on Whole library for this device.
- **Streaming playback from the peer.** More moving parts in the player
  for a gain that a local network makes small.
- **A `Fetcher`** ("fetch this file from this peer, now, while I wait",
  the first implementation). Natural on desktop, impossible on mobile
  without faking it; and its in-memory queue loses what finishes while the
  app is away.
- **The Rust client on mutual TLS for desktop, tickets for mobile only.**
  Two ways to download, and the desktop would not test the mobile one.
- **Resuming** (`Range`, partial files). Saves a second on a cut file,
  costs a protocol feature, partial-file rules and their tests.
- **Plain HTTP for tickets.** Needs a second listener, and lets anyone on
  the Wi-Fi read the files, not only an impersonator.
- **Forgetting missing files** (removing the row). Silent for the user,
  who would see a track become "not downloaded" without knowing why.
- **Asking peers which files they have** before downloading. The ticket
  answer says it, for the batch, at no extra cost.
- **A `downloading` value in `tracks.on_device`.** A download's rows come and
  go often; a table of its own is a smaller write than the track rows.
- **`on_device` given by the reports** (`AcquiredFiles` of this device, the
  first version). A file then showed on this device only once reported, and
  an imported track first registered as not here. The reports now wait for
  the arrivals; the screen follows the storage.
- **A per-file map of the queue in the published state** (the first
  `DownloadState` counted waiting and running files from it at every event
  and progress tick): O(queue) per tick, too slow with 10,000 files queued.
- **The albums' `local`, `bytes`, `local_bytes` in the `albums`
  materialized view.** Turso 0.9.0-pre.2 keeps `SUM(CASE …)` right through
  inserts, availability changes and deletes (checked by a probe), but the
  grid needs a per-page query anyway for `downloading`, which the same
  query counts with the rest; a view change would also change the schema
  version.
- **Refreshing the whole library on a timer while files arrive** (the
  first version: every second, and at the end of a batch). The generation
  says when something changed; the visible queries cost the screen.

## Open questions

- **Which member to ask first**: in member order; the members reported in
  `remote_storage` would answer more often. A report may only change the order,
  never prevent asking a member.
- **Forgetting a `missing` file** without downloading it (the track
  becomes "not downloaded"): not offered; downloading the track again,
  putting the file back or importing it again are the ways.
- **Removing a track whose last copy is deleted** (`DeleteTrack`,
  replicated to every member): not decided. `DeleteFiles` deletes the file
  and keeps the track; `plan_removal` counts these last copies so that the
  confirmation warns.
- **When the automatic downloads' queue ends**: it asks for no run, so the files
  left out for lack of space wait for the next ask (a sync round, a catalog
  change, a settings change; a device without peers: its next start).
- **Detecting `missing` without use**: a scan at start, or when the
  library opens? For now only when a file is looked for.
- **Hashing files found again**: a disk of 100,000 tracks plugged back
  means hashing them all. Done anyway for now; may be relaxed (size and
  modification time) later.
- **The UI**: both apps draw rows' file states, collections' buttons and
  badges, a top-bar icon with an overview of the downloads, scoped cancel
  and removal with their confirmations. Mobile also has a storage screen:
  the collections with files here, largest first
  (`TapeApp::storage`, one `GROUP BY … HAVING` query), and the disk's
  space. The mobile bridge pushes the views as they change (the whole
  state per session, then the changed `AppDto` fields), so the downloads'
  progress sends the downloads alone.
- **iOS real-device validation**: the Swift delegate, persisted attempts/outcomes,
  cancellation and local-network permission support are implemented. Suspension,
  background wake/relaunch, TLS challenges and permission behavior need a real
  iPhone. Rust mDNS's multicast-entitlement requirement remains open (0004);
  no entitlement has been requested. Live Activity updates while suspended
  also need a real iPhone.
- **Android scheduling limits**: foreground workers remain subject to the OS's
  quotas, data-sync time limits and user force-stop policy; no download resuming
  is implemented. Certificate pinning remains a later change (section 6).
- **Android notifications**: `POST_NOTIFICATIONS` is declared but never
  requested at runtime, so on Android 13+ the progress notification may not
  show; the foreground service still runs.

## Consequences

- The code that differs per platform is `tape-downloader`'s
  implementations, and nothing else; `tape-transfer` and the app know only
  the trait.
- A download is in progress if and only if its row says `downloading`; a
  file is played or sent only if its row says `present`, which it says
  only once checked.
- The app deletes a file of its folders in three cases only: a download
  that did not end `present`, a file no library of the device uses
  any more (asked of every library just before; if one cannot be read,
  nothing is deleted), and the user's explicit deletion of a scope's audio
  files (`DeleteFiles`). It never touches the user's own files. The second
  case runs when the device leaves a library, after the downloads were
  cancelled, and skips the `downloading` rows
  ([0003](0003-device-storage.md)).
- `DeleteFiles(scope)` (a track's file from its row, an album's, an
  artist's, a tag's, the library's: the mobile Storage screen's
  "Remove all downloads…"), in this order:
  1. It reads the scope's tracks and their audio blobs, and cancels their
     downloads except for blobs kept by a chosen tag (`cancel`, above),
     without waiting for the downloader to stop writing. Cancelled downloads
     cannot become `present`, and only `present` rows are deleted.
  2. Holding the player's command guard until the end, it reads the
     blobs' `present` rows (one read) and keeps, counting each: the file
     of the track playing, files kept by a chosen tag, files outside the
     app's folders, and those another library recorded on the device uses (one check of the other
     libraries; one that cannot be read refuses it all, except one made by
     another version of the app: not checked, and a warning names it,
     [0003](0003-device-storage.md)).
  3. It goes round by round of `MAX_FILES_PER_OPERATION` files, each round
     written, deleted and shown before the next. A round writes one
     `ReleasedFiles` ([0001](0001-operation-log-and-replication.md))
     before deleting (a crash between leaves a file
     reported absent while it is there, reported again at the next
     opening; a failed write is reported again); deletes the files off the
     async runtime; removes their rows in one transaction (the files are
     not downloaded, which is not `missing`); and finally makes the player forget
     their tracks, so that a window prepared before does not play them.
     Covers stay.
  4. A file that cannot be deleted keeps its row, is reported again and
     fails the command; the others are gone. The outcome is the downloads'
     message ("Deleted 12 downloaded files (80.0 MB). Kept 1: playing.");
     for one track, a file kept is refused with its reason instead.

  A file no other member reported having (a last copy) is deleted too;
  the confirmation warns first, from `plan_removal`. The track stays.
- One server, one port; HTTP/1.1 connections reach
  only `/t/`.
- Tests: the common part against a fake downloader (jobs that finish,
  fail on either side or with a full disk, are cancelled, send a wrong
  file, end while the app is away, are leftovers at start; the counters);
  the desktop downloader and the ticket routes over localhost; the
  catalog's collection counts and `downloading` table; the app end to end
  with two devices (a missing track downloaded again, scoped removal, the
  table filled at open); and the two-machine probe
  (`crates/app/examples/lan_probe.rs`).

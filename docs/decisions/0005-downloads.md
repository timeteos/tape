# 0005: Downloading files from other devices

- Status: Accepted; desktop, Android and iOS implemented (mobile uses UniFFI).
  iOS uses a background URLSession host through UniFFI; live progress UI pending
- Date: 2026-11-04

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
  library. Nothing downloads by itself, with one exception: joining a
  library fetches its covers, once (section 4, "Covers at join").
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
crates/data/catalog/     tape-catalog      which blobs a track, an album, a tag, the library need
crates/app/src/downloads.rs                wiring, and the commands Download / CancelDownloads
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
still verifies their hashes. Failed/cancelled files are removed. Optional local
completion notifications request permission on the first download; a Live Activity
extension for continuous progress is not yet provided. Force-quitting the app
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

Android uses WorkManager 2.12.0 with one unique work per blob id and `KEEP`:
submitting an active blob again does not replace its job or destination.
Requests require a connected network. A foreground `CoroutineWorker` streams
over HTTPS/HTTP 1.1 with a per-client certificate and hostname verifier (section
6); redirects are refused. It reports bytes to WorkManager and a progress
notification, with the `dataSync` foreground service type and permissions.
The Rust progress watch is optional and is not supplied on Android.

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
    Failed { id: BlobId, reason: String },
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
    /// Bytes received by the running jobs, if this platform reports them
    /// (it may show them itself, in a notification).
    fn progress(&self) -> Option<watch::Receiver<Progress>> { None }
}

pub fn platform(events: EventSender) -> Arc<dyn Downloader>;
```

A downloader carries bytes and nothing else: it does not check files, pick
peers or retry. A failed job deletes what it wrote. The desktop one runs 3
jobs at a time.

### 3. The device storage: the `storage` table

The device database is renamed `device.db` (from `config.db`). It holds:

```sql
CREATE TABLE storage (
    blob_id TEXT PRIMARY KEY,
    path    TEXT NOT NULL,
    status  TEXT NOT NULL,  -- present | downloading | missing
    size    INTEGER NOT NULL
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
    `present` ([0006](0006-importing-files.md), section 4).
- **`size`**: checked before the hash, which is slower.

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
(`AcquiredFile` and `ReleasedFile`, [0001](0001-operation-log-and-replication.md),
section 4): reports, never read to play or send a file.

**The "on this device" filter.** `AppCommand::SetLocalOnly(bool)`, kept with the
catalog's state like the search, shows the tracks, albums and artists with
`tracks.availability = 'local'`, and combines with tags and search: albums and
artists are those with at least one track that matches. This works in SQL because
the column is in the library's database, whereas `storage` is not. Artist queries
take no filter today and are extended for it. The page of an album or an artist
ignores the filter, so that what is missing there can be seen and downloaded. The
filter can show a `missing` file (same section of 0001). For each track, the UI can
list the members reported in `remote_storage`.

### 4. Downloading: the common part

In `tape-transfer`, the same on every platform, around the `Downloader`:

1. **Asked** for an album, a tag, the library: the catalog lists the
   blobs, with their kind (audio, cover) and size; the storage keeps those
   neither `present` nor already `downloading` (one job per blob on the
   device, whoever asked). Those already `present` are reported
   ([0001](0001-operation-log-and-replication.md), `AcquiredFile`).
2. **Tickets**: the first member of the open library is asked, over the
   authenticated connection, for a ticket for all of them (section 5). It
   answers which it has, with their extension.
3. **Submit**: each file the member has is recorded `downloading` first,
   then handed over as a job, written directly to its final path
   (`<storage>/<kind>/<hash>.<ext>`).
4. **Finished**: the file's size and BLAKE3 hash are checked; it becomes
   `present` (thumbnails for a cover). A file that does not match is
   deleted and counts as failed. The open session is told, to report it
   ([0001](0001-operation-log-and-replication.md), `AcquiredFile`).
5. **Failed** (unreachable, ticket expired or refused, wrong file), or
   files the member did not have: the next member is asked, once each;
   when none is left, the file is failed and its row removed. Nothing is
   retried on its own after that: the user asks again. Each time a member
   does not answer or a transfer from it fails (not when it merely lacks
   the file), the app is told (`Sources::member_failed`) and starts a sync
   at once, so that the UI learns the member is gone
   ([0001](0001-operation-log-and-replication.md), "Who starts a sync").
6. **At start**, and whenever the downloader's events were missed: every
   `downloading` row the downloader no longer runs (`active()`) is settled
   by its file: there and matching its size and hash, it becomes
   `present`; otherwise the file is deleted and the row removed. If
   `active()` is unknown (`None`), nothing is settled: the rows wait for
   the next start or for each job's own event. Events only make this
   quicker: the file itself is the truth, so a crash between an event and
   its row, or a job ending between `active()` and the check, loses
   nothing.

**Covers at join.** A device that joins a library has an empty album grid
until its covers arrive, so it fetches them by itself, covers only, never
audio. Joining sets a flag in the device database (`covers_wanted:<library
id>`, `config_store_meta`). The sync loop reads it when the library opens;
after the first round in which a sync succeeded (`sync_with` pulls the
member's whole log before it returns, so the catalog lists the covers), it
requests every cover of the catalog in one batch and clears the flag. A
round without a success keeps it for a later one. The flag is persisted, so
quitting before the first sync does not lose the request: the next open
reads it again. Creating a library sets no flag, and a later open of a
joined library asks for nothing. This is not a user command: no "Nothing to
download" message and no error shown; failures are those of any download
(item 5). Leaving a library clears the flag.

Writing directly to the final path needs no rename: the row's status, not
the file's name, says whether it can be read. The extension a peer sends
is used only if it is short, lowercase letters and digits; otherwise the
file has none.

The batch's state (`DownloadState`: files downloading, done, failed, the
latest failures, and bytes when the platform reports them) is a `watch`,
shown in the UI as today. It is not persisted: after a restart, what is
still `downloading` is shown, and what failed while the app was away is
simply not downloaded. `cancel` cancels every job still running and
removes their rows.

### 5. The protocol: tickets

A platform downloader cannot present our client certificate, so every
download, desktop included, goes through a ticket: one way to download,
and what the desktop tests is what mobile uses.

- **`POST /p/tape.tickets/1`**, on the sync connection (mutual TLS, a
  trusted member): a library id and a list of blobs. The answer: a token
  (256 random bits), and for each blob the device has *and that library
  uses*, its extension: a member of one library gets nothing of another
  library's files, although the files are stored per device. A ticket
  lives 6 hours, in memory only (a restart of the server voids it).
- **`GET /t/<token>/<blob>`**: the file, if the ticket covers it, its
  requester is still trusted, and the file is still `present`: checked at
  every request, not only when the ticket was made. On the
  same port, over TLS, **without a client certificate**: the token is the
  authorization. The server therefore accepts connections without a client
  certificate, and refuses them anything but this route; the sync routes
  still require a trusted certificate. Since anyone may open such a
  connection, they are kept cheap: HTTP/1.1 (every platform downloader
  speaks it), one request each, headers within seconds, a file dropped when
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

To add later if wanted: each downloader checks the server's certificate
against the peer's key, which the trust store already has ("pinning");
the job would carry the key. Easy on desktop and with OkHttp; on
iOS, a background `URLSession` must wake the app to answer the TLS
challenge.

## Alternatives considered

- **Downloading everything automatically.** Rejected by the user: files
  are large and a device should hold what its user wants.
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

## Open questions

- **Which member to ask first**: in member order; the members reported in
  `remote_storage` would answer more often. A report may only change the order,
  never prevent asking a member.
- **What the user can do about a `missing` file** from the UI: download
  it again, or forget it (remove the row, the track becomes "not
  downloaded"). Neither exists yet: putting the file back or importing it
  again are the only ways.
- **Detecting `missing` without use**: a scan at start, or when the
  library opens? For now only when a file is looked for.
- **Hashing files found again**: a disk of 100,000 tracks plugged back
  means hashing them all. Done anyway for now; may be relaxed (size and
  modification time) later.
- **The UI** has track and whole-library download actions on mobile, and
  "Delete downloaded music" in its settings; albums and tags are commands
  without buttons yet.
- **iOS real-device validation**: the Swift delegate, persisted attempts/outcomes,
  cancellation and local-network permission support are implemented. Suspension,
  background wake/relaunch, TLS challenges and permission behavior need a real
  iPhone. Rust mDNS's multicast-entitlement requirement remains open (0004);
  no entitlement has been requested. Live Activity progress remains pending.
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
  nothing is deleted), and the user's explicit deletion of a track's file
  (`DeleteTrackFile`) or of every track's (`DeleteAllTrackFiles`). It
  never touches the user's own files. The second
  case runs when the device leaves a library, after the downloads were
  cancelled, and skips the `downloading` rows
  ([0003](0003-device-storage.md)). The third refuses, with nothing
  changed, unless the row is `present`, the track is not playing, the path
  is in the app's folders and no other library recorded on the device uses
  the file (if one cannot be read, it refuses). It then writes
  `ReleasedFile` ([0001](0001-operation-log-and-replication.md)), deletes
  the file and removes the row (the file is not downloaded, which is not
  a `missing` file), and makes the player forget the track. Covers stay.
- `DeleteAllTrackFiles` (the mobile settings' "Delete downloaded music",
  to download the library again) does the same for the audio of every
  track of the open library, in batches: one read of the `present` rows,
  one check of the other libraries, `ReleasedFile` in batches of 500,
  the files deleted off the async runtime, the rows removed in one
  transaction. It first cancels the downloads and waits up to five
  seconds for them to stop (else it refuses, nothing changed), so no
  file becomes `present` meanwhile; then, holding the player's command
  guard, it clears the player (every track goes) if anything is to be
  deleted. It keeps, and counts in its message, the files outside the
  app's folders and those another recorded library uses. The confirmation
  explains that a file with no other copy cannot be downloaded again. A library
  that cannot be read refuses it all. A file that cannot be deleted keeps
  its row, is reported again and fails the command; the others are gone.
  The outcome is the downloads' message.
- One server, one port; connections without a client certificate reach
  only `/t/`.
- Tests: the common part against a fake downloader (jobs that finish,
  fail, send a wrong file, end while the app is away, are leftovers at
  start); the desktop downloader and the ticket routes over localhost;
  the app end to end with two devices; and the two-machine probe
  (`crates/app/examples/lan_probe.rs`).

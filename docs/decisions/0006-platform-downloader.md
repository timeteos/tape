# 0006: Downloads through a platform downloader, into the device storage

- Status: Proposed
- Date: 2026-11-04
- Supersedes [0005](0005-downloads.md); revises the `storage` table of
  [0003](0003-device-storage.md) and section 4 of
  [0004](0004-network-and-pairing.md)

## Context

0005 downloads with a `Fetcher`: "fetch this file from this peer, now,
while I wait". That is the desktop's way. A mobile system works the other
way round: the app hands it a list of jobs, the system runs them maybe
after the app was killed, and the app learns the outcome later, maybe at
its next start. A mobile `Fetcher` would have had to fake waiting, and the
queue, which lives in memory, could not take in files finished while the
app was away.

So the design follows the most constrained platform: **every platform,
desktop included, hands jobs to a `Downloader` and is told when they end.**
The desktop downloader is a plain one we write, that dies with the
process; the mobile ones call the system's background services. The app
sees one trait and does not know which.

Decided with the user:

- **No resuming.** A download that fails is deleted and done again from
  the start. On a local network a file takes a second or two.
- **Progress is optional**: a mobile system may show it in its own live
  notification; then the Rust side reports nothing more than files done.
- **No protection against a device impersonating a peer** on the local
  network (see section 5): not worth it for this app, for now.
- **Files belong to the device, not to a library** (0003): one table,
  `storage`, in the device database, says for each blob where its file is
  and in what state. A file that disappeared is marked `missing`, not
  forgotten, so that the UI can tell the user.

## Decision

### 1. The crate: one folder, one trait, compiled per platform

```text
crates/net/downloader/          tape-downloader
  src/lib.rs                      the trait Downloader; Job, Event, Progress
  src/desktop.rs                  #[cfg(not(any(target_os = "android", target_os = "ios")))]
  src/android.rs                  #[cfg(target_os = "android")]: JNI calls to WorkManager
  src/ios.rs                      #[cfg(target_os = "ios")]: background URLSession
```

`tape_downloader::platform()` returns the implementation of the platform
it is compiled for; the app only holds an `Arc<dyn Downloader>`. The trait
exists for that and for tests (a fake downloader). The Kotlin worker and
the Swift session delegate live in the mobile apps; the crate holds their
Rust side. Until they exist, the desktop implementation compiles on mobile
too (it works while the app is in the foreground).

```rust
pub struct Job {
    pub id: BlobId,
    pub url: String,           // a ticket URL (section 4)
    pub destination: PathBuf,  // the final path of the file
}

pub enum Event {
    Finished(BlobId),
    Failed { id: BlobId, reason: String },
}

pub trait Downloader: Send + Sync {
    /// Hand jobs over. Returns once they are accepted (on mobile: recorded
    /// by the system), not when they are done.
    fn submit(&self, jobs: Vec<Job>);
    /// Stop jobs; their files are deleted.
    fn cancel(&self, ids: &[BlobId]);
    /// The jobs this downloader still runs (on desktop, after a restart:
    /// none).
    fn active(&self) -> Vec<BlobId>;
    /// Every job ends with exactly one event, even if it ended while the
    /// app was not running: such events are delivered at the next start.
    fn events(&self) -> EventStream;
    /// Bytes received by the running jobs, if this platform reports them
    /// (it may show them itself, in a notification).
    fn progress(&self) -> Option<watch::Receiver<Progress>> { None }
}
```

A downloader carries bytes and nothing else: it does not check files, pick
peers or retry. A failed job deletes what it wrote.

### 2. The device storage: the `storage` table

The device database is renamed `device.db` (from `config.db`). It holds:

```sql
CREATE TABLE storage (
    blob_id TEXT PRIMARY KEY,
    path    TEXT NOT NULL,
    status  TEXT NOT NULL,  -- present | downloading | missing
    origin  TEXT NOT NULL,  -- user | app
    size    INTEGER NOT NULL,
    reference INTEGER NOT NULL DEFAULT 1  -- libraries of this device using it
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
  problem. Downloading the file again, or importing it again, makes it
  `present`.
- **`origin`**: `user` for a file the user imported, in their own folders:
  the app never deletes or moves it. `app` for a file in the app's folders
  (downloads, covers extracted at import): the app may delete it, to free
  space.
- `size` gives the space used, for freeing space later.
- **`reference`**: how many libraries of this device use the blob (which
  ones is not recorded). 1 when the row is made, by the library that
  imports or downloads it; another library importing or downloading the
  same blob adds 1; a library removed from the device, or no longer using
  the blob, takes 1 off. At 0, no library needs the file: an `app` file
  may be deleted.

No blob, no row: a file never seen on this device has no row. Thumbnails
are not in the table; they are made from the cover and named by its hash.

0003 kept references as one row per `(blob, library)` rather than an
integer, because an integer is not idempotent: the library database and
the device database are two files, updating both cannot be atomic, and an
import interrupted between the two and redone counts twice. The counter is
kept anyway, for its simplicity, as a **cache that can be wrong and is
rebuilt**: counting, for each blob, the libraries of the device whose
catalog uses it gives the true value. It is rebuilt when a library is
added to or removed from the device, and before anything is deleted to
free space, so a drift never deletes a file a library needs.

The libraries' `blob_cache` table goes away; the catalog only says which
blobs a track, an album or a tag needs.

### 3. Downloading: the common part

In `tape-transfer`, the same on every platform, around the `Downloader`:

1. **Asked** for an album, a tag, the library: the catalog lists the
   blobs, the storage keeps those not `present`.
2. **Tickets**: the first member is asked, over the authenticated
   connection, for a ticket for all of them (section 4). It answers which
   it has, with their extension.
3. **Submit**: a job per file it has, written directly to its final path
   (`<storage>/<kind>/<hash>.<ext>`), each recorded `downloading`.
4. **Finished**: the file's size and BLAKE3 hash are checked; it becomes
   `present` (thumbnails for a cover). A file that does not match is
   deleted and counts as failed.
5. **Failed**, or files the first member did not have: the same with the
   next member, then the next; when none is left, the file is failed and
   its row removed (or put back to `missing` if it was).
6. **At start**: the events missed while the app was away are taken in;
   then `downloading` rows the downloader no longer runs (`active()`) are
   leftovers: their file is deleted, their row removed.

Writing directly to the final path needs no rename: the row's status, not
the file's name, says whether it can be read.

The batch's state (`DownloadState`: files downloading, done, failed, the
latest failures, and bytes when the platform reports them) is a `watch`,
shown in the UI as today. `cancel` cancels the jobs and removes their
rows.

### 4. The protocol: tickets

A platform downloader cannot present our client certificate, so every
download, desktop included, goes through a ticket: one way to download,
and what the desktop tests is what mobile uses.

- **`POST /p/tape.tickets/1`**, on the sync connection (mutual TLS, a
  trusted member): a list of blobs. The answer: a token (256 random bits),
  and for each blob the device has, its extension. A ticket lives a few
  hours, in memory only; removing the member who asked revokes it.
- **`GET /t/<token>/<blob>`**: the file, if the ticket covers it. On the
  same port, over TLS, **without a client certificate**: the token is the
  authorization. The server therefore accepts connections without a client
  certificate, and refuses them anything but this route; the sync routes
  still require a trusted certificate. It speaks HTTP/1.1 and HTTP/2, which
  platform downloaders use.
- The URL holds the peer's address at the time of the ticket. If it
  changes, the job fails and is retried (step 5) with a fresh ticket from
  the address discovery found.

`GET /blob/<id>`, `Range` and `x-tape-extension` of 0005 go away.

### 5. Not protected: a device impersonating a peer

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

- **The `Fetcher` of 0005** (Rust waits for each file). Natural on
  desktop, impossible on mobile without faking it; and its in-memory queue
  loses what finishes while the app is away.
- **The Rust client on mutual TLS for desktop, tickets for mobile only.**
  Two ways to download, and the desktop would not test the mobile one.
- **Resuming** (`Range`, partial files). Saves a second on a cut file,
  costs a protocol feature, partial-file rules and their tests.
- **Plain HTTP for tickets.** Needs a second listener, and lets anyone on
  the Wi-Fi read the files, not only an impersonator.
- **Forgetting missing files** (removing the row). Silent for the user,
  who would see a track become "not downloaded" without knowing why.
- **Storage rows per library** (0003). Two libraries holding a track would
  disagree on its file; the device has one file per blob.
- **References as `(blob, library)` rows** (0003). Idempotent, but a
  second table for what a count, rebuilt before it matters, also gives.

## Open questions

- **Which member to ask first**: in member order; the one synced most
  recently would answer more often.
- **Freeing space**: deleting `app` files of an album or a tag, without
  deleting the tracks. The table allows it; not done.
- **Detecting `missing` without use**: a scan at start, or when the
  library opens? For now only when a file is looked for.
- **Mobile implementations**: the Kotlin worker and the Swift delegate,
  their persisted events, and the permissions (local network on iOS and
  recent Android).

## Consequences

- The code that differs per platform is `tape-downloader`'s
  implementations, and nothing else; `tape-transfer` and the app know only
  the trait.
- A download is in progress if and only if its row says `downloading`; a
  file is played or sent only if its row says `present`, which it says
  only once checked.
- The app never deletes a `user` file, and deletes an `app` file only
  after rebuilding its `reference` count and finding 0.
- One server, one port; connections without a client certificate reach
  only `/t/`.

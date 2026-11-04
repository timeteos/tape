# 0005: Downloading files from other devices

- Status: Accepted; implemented on desktop. Mobile downloaders (Android,
  iOS) are not written yet: the desktop one is used everywhere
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
  library. Nothing downloads by itself.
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
  src/desktop.rs                  #[cfg(not(any(target_os = "android", target_os = "ios")))]
  src/android.rs                  #[cfg(target_os = "android")]: JNI calls to WorkManager
  src/ios.rs                      #[cfg(target_os = "ios")]: background URLSession
```

`tape_downloader::platform(events)` returns the implementation of the platform
it is compiled for; the app only holds an `Arc<dyn Downloader>`. The trait
exists for that and for tests (a fake downloader). The Kotlin worker and
the Swift session delegate live in the mobile apps; the crate holds their
Rust side. Until they exist, `platform()` returns the desktop
implementation on mobile too (it works while the app is in the
foreground): the `cfg` above is the target, not the first step.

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

/// Every job ends with exactly one event, sent to the channel given to
/// `platform(events)`: even if it ended while the app was not running
/// (delivered at the next start), even if it was cancelled.
pub trait Downloader: Send + Sync {
    /// Hand jobs over. Returns once they are accepted (on mobile: recorded
    /// by the system), not when they are done. A job for a file already
    /// being downloaded is ignored.
    fn submit(&self, jobs: Vec<Job>);
    /// Stop jobs; their files are deleted, and their `Failed` events are
    /// sent before this returns (a job is named by its file: a later job
    /// for the same file must not be mistaken for it).
    fn cancel(&self, ids: &[BlobId]);
    /// The jobs this downloader still runs (on desktop, after a restart:
    /// none).
    fn active(&self) -> Vec<BlobId>;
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
    origin  TEXT NOT NULL,  -- user | app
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
  bring it back), and a cover written at import does not replace it. Its
  row changes only when:
  - the file is found again at its place (a disk plugged back): it is
    hashed before it is `present` again, since the app does not trust a
    file it lost sight of;
  - the user imports the file again, from wherever it is now: the import
    records it there, `present`.
- **`origin`**: `user` for a file the user imported, in their own folders:
  the app never deletes or moves it. `app` for a file in the app's folders
  (downloads, covers extracted at import): the app may delete it, to free
  space.
- `size` gives the space used, for freeing space later.

One row per blob: a file the device already has (wherever it is) is
neither downloaded nor imported again; the first place it was found
stays. No blob, no row: a file never seen on this device has no row. Thumbnails
are not in the table; they are made from the cover and named by its hash.

**No reference count.** Which libraries use a file is not stored: it is
asked of the libraries (every library database of the device) when a file
might be deleted. That is slower than reading a counter, but deleting is
rare, and a counter kept next to the libraries would drift: a library
starts using a file through sync without importing or downloading it.

**Freeing space** removes the files and their rows: the tracks become "not
downloaded", which is not a problem to report, unlike `missing`.

The libraries have no table of files: the catalog only says which blobs a
track, an album or a tag needs (`Catalog::files`).

### 4. Downloading: the common part

In `tape-transfer`, the same on every platform, around the `Downloader`:

1. **Asked** for an album, a tag, the library: the catalog lists the
   blobs, with their kind (audio, cover) and size; the storage keeps those
   neither `present` nor already `downloading` (one job per blob on the
   device, whoever asked).
2. **Tickets**: the first member of the open library is asked, over the
   authenticated connection, for a ticket for all of them (section 5). It
   answers which it has, with their extension.
3. **Submit**: each file the member has is recorded `downloading` first,
   then handed over as a job, written directly to its final path
   (`<storage>/<kind>/<hash>.<ext>`).
4. **Finished**: the file's size and BLAKE3 hash are checked; it becomes
   `present` (thumbnails for a cover). A file that does not match is
   deleted and counts as failed.
5. **Failed** (unreachable, ticket expired or refused, wrong file), or
   files the member did not have: the next member is asked, once each;
   when none is left, the file is failed and its row removed. Nothing is
   retried on its own after that: the user asks again.
6. **At start**, and whenever the downloader's events were missed: every
   `downloading` row the downloader no longer runs (`active()`) is settled
   by its file: there and matching its size and hash, it becomes
   `present`; otherwise the file is deleted and the row removed. Events
   only make this quicker: the file itself is the truth, so a crash
   between an event and its row, or a job ending between `active()` and
   the check, loses nothing.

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

- **Which member to ask first**: in member order; the one synced most
  recently would answer more often.
- **Freeing space**: deleting `app` files of an album or a tag, without
  deleting the tracks. The table allows it; not done.
- **What the user can do about a `missing` file** from the UI: download
  it again, or forget it (remove the row, the track becomes "not
  downloaded"). Neither exists yet: putting the file back or importing it
  again are the only ways.
- **Detecting `missing` without use**: a scan at start, or when the
  library opens? For now only when a file is looked for.
- **Hashing files found again**: a disk of 100,000 tracks plugged back
  means hashing them all. Done anyway for now; may be relaxed (size and
  modification time) later.
- **The UI** only has "Download all files" in the library info; albums and
  tags are commands without buttons yet.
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
- The app never deletes a `user` file. It deletes an `app` file in three
  cases only: a download that did not end `present`; a file no library of
  the device uses any more (asked of every library just before; if one
  cannot be read, nothing is deleted); and freeing space, when the user
  asks for it (the tracks stay).
- One server, one port; connections without a client certificate reach
  only `/t/`.
- Tests: the common part against a fake downloader (jobs that finish,
  fail, send a wrong file, end while the app is away, are leftovers at
  start); the desktop downloader and the ticket routes over localhost;
  the app end to end with two devices; and the two-machine probe
  (`crates/app/examples/lan_probe.rs`).

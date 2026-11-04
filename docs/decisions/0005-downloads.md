# 0005: Downloading files from other devices

- Status: Accepted; implemented on desktop. To be superseded by
  [0006](0006-platform-downloader.md) once accepted
- Date: 2026-11-03

## Context

Syncing ([0004](0004-network-and-pairing.md)) brings every device the whole
library, but not the audio files: a device that joined sees all the tracks
and can play none. Files are large (5 to 50 MB a track), identified by the
BLAKE3 hash of their content (`BlobId`), and live in a different place on
every device ([0003](0003-device-storage.md)).

Decided with the user:

- **On demand only**, in batches: a track, an album, a tag, or the whole
  library. Nothing downloads by itself.
- **No streaming playback**: a track plays from a file on disk or not at
  all. On a local network a whole file arrives in a second or two.
- **Mobile differs**: a long download must survive the app being
  suspended, so it is handed to the system (WorkManager, background
  `URLSession`). The code that differs must be small and isolated.

## Decision

### 1. Where the code lives

```text
crates/net/network/src/files.rs     HTTP: GET /blob/<id> (server) and LanNetwork::download (client)
crates/net/transfer/                tape-transfer, the same on every platform:
  src/lib.rs                          the traits: Fetcher, Store, Sources; Wanted, FileKind
  src/downloads.rs                    the queue (Downloads), checking files, the batch's state
  src/lan.rs                          LanFetcher (feature lan): the desktop Fetcher
crates/data/catalog/src/blob_cache.rs   Catalog::missing_files(filter)
crates/app/src/downloads.rs         the app's implementations, and the commands
```

The network crate keeps HTTP, because it owns the server, the connections
and the trust check; files are one more route on the same connections.
`tape-transfer` knows nothing of HTTP: it decides what to download, from
whom, checks it and reports progress.

### 2. What differs per platform: one trait

```rust
pub trait Fetcher {
    /// Download `blob` from `peer` into `partial`, after what it holds.
    fn fetch(&self, peer, blob, partial: &Path) -> Result<Fetched, FetchError>;
}
```

- **Desktop**: `LanFetcher`, the Rust client (`LanNetwork::download`),
  while the app runs.
- **Mobile, later**: the system's background downloader. It cannot present
  our client certificate, so Rust will first ask the peer for a ticket (a
  URL valid a few hours), as planned in 0004 section 4. Only the fetcher and
  that route are new; the queue, the checks and the store do not change.

The fetcher is a platform service, like the storage and the audio backend:
`TapeAppServices::fetcher`, a `FetcherFactory` (it gets the network, to
which a mobile fetcher will ask for tickets). `LanFetcherFactory` is the
desktop one and the default.

`Store` (where files go) and `Sources` (whom to ask) are traits too, but
for tests and to keep `tape-transfer` free of the catalog, not because
platforms differ: the app implements them once.

### 3. The protocol

- `GET /blob/<64 hex digits>` on the sync connections (TLS, HTTP/2), for
  trusted devices only, checked on every request as for syncing. `404` if
  the device does not have the file.
- The file is sent as it is read, never whole in memory.
- **Resuming**: `Range: bytes=<offset>-`, answered `206`. A download cut
  short keeps its partial file and continues from it, possibly from
  another device: the content is the same whoever sends it.
- The extension of the sender's file travels in `x-tape-extension`, so that
  the receiver names its copy like it (players look at it).
- A download that receives nothing for 30 s is dropped and resumed later.

### 4. Checking

The queue checks every finished file, whoever fetched it: its size, then
its BLAKE3 hash, against what the library says. A file that does not match
is deleted and the next device is asked. Checking after the fact rather
than while receiving is what makes it the same for a platform downloader,
which only hands back a file.

### 5. The queue

- A few files at a time (3). Each one: skip it if this device has it; ask
  the members in turn (`AppPeers::sync_targets`) until one sends it; check
  it; move it into place (a rename: the partial file is next to the final
  one, `<hash>.part`); record it in `blob_cache`.
- A device that resumed a partial file and whose result is wrong is asked
  once more from the start: the bad bytes may be the partial file's (left
  by another device, or from before), not its own.
- Requesting files already waiting or running adds nothing.
- **Batches**: a batch starts when files are requested while nothing is
  downloading, and lasts until the queue is empty. Its state
  (`DownloadState`: a batch number, waiting, running, done, failed, bytes,
  the latest failures with their reason) is a `watch`; the app shows it in
  `LibraryInfoViewModel::downloads` and refreshes the views as files
  arrive (at most every second, and at the end).
- Progress counts whole files, not bytes as they arrive: a platform
  downloader may only report the end.
- `CancelDownloads` drops what is waiting; what is running finishes.
- A track's batch includes its cover. Thumbnails of a downloaded cover are
  made on a blocking thread, and not at all for covers over 32 MB (the
  original is shown).

### 6. Storage: `blob_cache` stays for now

0003 plans a device-wide storage (one table for every library of the
device). Downloads do not need it yet: files go to the app's storage under
their hash, so two libraries naturally share one copy, and each library's
`blob_cache` records where it is, like imported files. Moving to the
device storage changes `AppStore` only.

## Alternatives considered

- **Downloading everything automatically.** Rejected by the user: files
  are large and a device should hold what its user wants.
- **Streaming playback from the peer.** Rejected: more moving parts in the
  player for a gain that a local network makes small.
- **A separate file server** (another port, plain HTTP for platform
  downloaders). Two servers, two trust checks; the ticket route will serve
  platform downloaders on the same server.
- **Hashing while receiving.** Saves reading the file once more, but only
  works for the Rust client.
- **Asking peers which files they have** before downloading. With a
  handful of devices, asking in turn and taking `404` costs less than
  keeping that knowledge up to date.

## Open questions

- **Which device to ask first.** In member order for now; the one synced
  most recently (sync activity) would answer more often.
- **Freeing space**: removing downloaded files of an album or a tag, without
  deleting the tracks. Not done.
- **The UI** only has "Download all files" in the library info; albums and
  tags are commands without buttons yet.
- **Mobile**: the ticket route and the platform fetcher. And one more
  thing than the fetcher: the queue lives in memory, for as long as the
  library is open. A system downloader may finish after the app was
  stopped, so mobile will also need the jobs persisted (what was asked,
  where its partial file is, with its extension) and a way to take in a
  file finished while the app was away. Until then the guarantee is
  narrower: downloads run while the app runs, and a file cut short when it
  stops resumes at the next request.
- **Real interruptions** (a connection dropped mid-file) are tested with
  fake devices, not over the real network: resuming is tested there from a
  partial file written beforehand.

## Consequences

- The only code to write for mobile downloads is a `Fetcher` (and the
  ticket route it needs); nothing else in `tape-transfer` or the app may
  assume the Rust client.
- `tape-transfer` does not depend on the catalog or on HTTP; the network
  crate does not decide what to download.
- A file is kept only once checked: nothing unchecked ever reaches the
  player.

## Implementation

- `tape-network` (`files.rs`, `tests/files.rs`): download, resume, a
  partial file longer than the original, unknown file, untrusted device,
  a device removed while its connection is open.
- `tape-transfer` (`tests/downloads.rs`, fake devices): a batch counted,
  files already here or queued skipped, devices asked in turn, a wrong file
  never kept, a cut download resumed from another device, bad bytes
  inherited from another device or left from before, failures and new
  batches with their numbers, no devices, cancelling before and during
  downloads.
- `tape-catalog`: `missing_files` by album, tag, library, including a file
  recorded but gone from the disk.
- `tape-app` (`tests.rs`): two apps pair, one imports, the other downloads
  the library; its files hash to the tracks' ids and play.

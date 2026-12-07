# tape-transfer

Downloading files from other devices, on demand: the part that is the same
on every platform. See [ADR 0005](../../../docs/decisions/0005-downloads.md),
sections 4 and 5.

## Owns

- `tickets`: the ticket protocol, `tape.tickets/1`, both sides. `ask` asks
  a member for a ticket for up to 1,000 files of a library; `TicketDesk`
  gives them (only for files of its open library that the device has),
  keeps them 6 hours in memory, and checks each download against them
  (`redeem`: the token, the file, its requester still a member). With the
  `lan` feature it is the network's `Tickets`.
- `Downloads`: one task that reacts to requests, ticket answers and the
  downloader's events. Each request comes with its `Sources`, which each
  file keeps. For each file: a ticket from the next member of its sources
  not asked yet, for their library; a `downloading` row, then a job for the
  downloader; when it
  ends, the size and BLAKE3 check, then the store takes it in. A failure on
  the peer's side moves to the next member (with none left, the file
  failed, kept in the failures unless its sources say `background()`:
  the app asks again by itself); this device's fails it at once; a full
  disk pauses the queue
  until a request queues a file; a cancellation drops it. At start, `downloading`
  rows the downloader no longer runs are settled by their content.
  `state()` is a `watch` of a small `DownloadState`: a generation bumped at
  each row change, files remaining and done with their bytes, the running
  files' bytes, the audio files finished last, this session's failures, the
  pause; counters kept as files
  change phase, so publishing never walks the queue. `cancel(blobs)` and
  `cancel_all()` stop files; `clear_failures()` forgets the failures.
- The traits the app implements: `Store` (the device storage and where
  files go), `Sources` (a library, its members and their addresses, given
  with each request), `Shelf` (what this device serves).

## Tests

- `tests/downloads.rs`, on the simulated network with real ticket desks, a
  fake downloader and an in-memory storage: a batch downloaded and checked
  with one ticket, files here or downloading not asked again, members asked
  in turn (one unreachable), a wrong file never kept, no members, cancelling
  some files then all, each failure kind (`Local`, `Cancelled`, `Peer`), a
  full disk pausing then resuming, the counters and bytes, a file asked
  again leaving the failures, the audio files finished last listed, a
  background request failing without a
  failure kept and asked again, leftovers settled at start, a download that
  ended while the app was away, two requests asked of their own members
  for their own library, tickets limited to the library and checked at
  every download, expiry.
- `tests/peer_trouble.rs`: which failures are reported to the app as a
  member failing (`Sources::member_failed`).
- `src/tickets/tests.rs`: the messages, and what they refuse.

## Does not

- speak HTTP or download: the platform's `Downloader` (`tape-downloader`)
  does, from the URLs it is given;
- know the catalog or the storage: the app turns an album, a tag or the
  library into files (`Catalog::files`), and implements `Store` and
  `Shelf`;
- download anything on its own: only what it is asked.

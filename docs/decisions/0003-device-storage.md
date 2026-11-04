# 0003. One storage per device, shared by all its libraries

- Status: Accepted; not implemented yet (files are still recorded in each
  library's `blob_cache`)
- Date: 2026-11-01

## Context

Audio files and cover art are identified by their content: a blob id is the
blake3 hash of the file. The same file can belong to several libraries on the
same device (a personal library and a shared family one), and it lives in a
different place on every device.

Storing file paths in the library tables mixes the two concerns: a library is
replicated, paths are not meaningful on another device, and two libraries
holding the same track would each keep their own copy and their own idea of
where it is.

## Decision

Each device has one device database, `device.db` (named `config.db` until
the storage is implemented), next to its library databases. It starts with two tables:

- **`libraries`**: one row per library on this device (id, name, where its
  database is).
- **`storage`**: the mapping from blob id to an actual file on this device,
  its state (`present`, `downloading`, `missing`), whether it is the
  user's file or the app's, and a reference count. Its columns are given in
  [0005](0005-downloads.md), section 3.

Library databases only ever mention blob ids ([0001](0001-sql-tables-are-the-read-model.md),
consequence 4). To play a track, the app asks the storage for the file behind
the track's blob id. Identical files are stored once per device, whatever the
number of libraries that contain them.

The storage does what it is told and nothing else: asked to delete a file,
it deletes it. Deciding *when* a file can go is the app's job, because it
depends on things the storage does not know. A track is not its file: on
mobile, the library shows tracks whose files are not on the phone, and the
user can remove downloaded files to free space without deleting the tracks.
Conversely, deleting a track does not have to delete its file, which another
track or another library may use.

To help the app decide, the storage keeps a reference count per blob: the
number of libraries of this device that use it, as an integer. An integer
is not idempotent (the library database and the device database are two
files, an update of both cannot be atomic, and an import interrupted and
redone counts twice), so the count is a cache: the true value is
rebuilt by asking each library whether it uses the blob, when a library is
added to or removed from the device and before anything is deleted. A
wrong count can therefore never delete a file a library needs.

### Why storage and network are abstracted

Both are traits, owned by the crates that use them, with one implementation
per platform ([0002](0002-crate-layout.md), rule 6). There are two reasons:

1. **Tests.** The replication protocol and the transfer of files are tested
   against a simulated network and an in-memory storage, deterministically,
   without sockets or disks.
2. **Desktop and mobile genuinely differ.**
   - *Storage:* on desktop a file is a path anywhere on disk. Android does not
     let an app write anywhere: it writes in its own private folders, and it
     reaches the user's music through the Storage Access Framework or
     MediaStore, which give `content://` URIs, not paths. The storage
     therefore records and hands out an opaque location (`storage.path`
     may be a URI), not a `PathBuf`. Files the app writes itself
     (downloads, covers) are always in its own folders, which are real
     paths on every platform.
   - *Network:* on desktop the app can download for as long as it runs.
     Mobile systems suspend apps in the background and their sockets with
     them, so a long download (a whole album, a whole library) must be
     handed to the platform's own background download service
     (WorkManager on Android, background `URLSession` on iOS); see
     [0005](0005-downloads.md). Replication stays
     foreground only: it exchanges small messages and runs while the app is
     open. Local discovery differs too (Android needs a multicast lock or
     NSD, iOS a local-network permission).

## Alternatives considered

- **Paths in the library tables.** Simple on one device; meaningless on the
  others and replicated by mistake, which is what happened with
  `RegisterTrack.source`.
- **One storage per library.** Each library would hold its own copy of a file
  shared with another library.
- **References as one row per `(blob, library)`.** Idempotent, but a
  second table for what a count, rebuilt before it matters, also gives.
- **The storage deciding on its own when to delete a file.** It would need
  to know about tracks, downloads and the user's choices, which are the
  app's.

## Consequences

- Target crates: `data/libraries` (the `libraries` table) and `data/storage`
  (the `storage` table and the platform-specific file access). The catalog
  depends on neither; `tape-app` wires them together.
- Removing a library from a device removes its references; the app then
  asks the storage to delete the files no other library uses and that are
  its own (`origin = app`). A user's file is never deleted.
- Whether a track's file is here, not here, or missing (was here, has
  disappeared) is a query on the storage, not a column of the library.
  Whether a peer has it is only known by asking ([0005](0005-downloads.md)).
- Storage operations that touch the disk can fail (a file deleted behind
  the app's back, a disk unplugged): the app is not alone on the disk.

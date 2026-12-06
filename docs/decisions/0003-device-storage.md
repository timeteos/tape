# 0003. One storage per device, shared by all its libraries

- Status: Accepted; the `storage` table is implemented (`tape-storage`),
  the `libraries` table is still in `tape-app`'s config store; the storage
  is one concrete type (`tape_storage::Storage`), not a trait with an
  implementation per platform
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
the storage is implemented), next to its library databases. Among its tables:

- **`libraries`**: one row per library on this device (id, name, where its
  database is).
- **`storage`**: the mapping from blob id to an actual file on this device
  and its state (`present`, `downloading`, `missing`). Every file it
  records is in the app's own folders: downloads, copies made at import
  ([0006](0006-importing-files.md)), covers. Its columns are given in
  [0005](0005-downloads.md), section 3.
- **`config_store_meta`**: among other keys, `device_settings`, this
  device's preferences ([0013](0013-device-settings.md)).

Library databases only ever mention blob ids ([0001](0001-operation-log-and-replication.md),
section 1). To play a track, the app asks the storage for the file behind
the track's blob id. Identical files are stored once per device, whatever the
number of libraries that contain them.

The storage does what it is told and nothing else: asked to delete a file,
it deletes it. Deciding *when* a file can go is the app's job, because it
depends on things the storage does not know. A track is not its file: on
mobile, the library shows tracks whose files are not on the phone.
Conversely, deleting a track does not have to delete its file, which another
track or another library may use.

Which libraries use a file is not stored in the device database: when a
file might be deleted, the app asks every library database of the device.
Deleting is rare, and a count kept next to the libraries would drift (a
library starts using a file through sync, without importing it). If a
library cannot be read, nothing is deleted. The one exception is a
deletion the user asks for (a scope's files, or tracks), which does not
check a library made by another version of the app: this build cannot open
it at all, it must be recreated, and it would otherwise block every
deletion. The app warns that it did not check it. Leaving a library still
refuses.

### Where the data folder is

The data root is the folder of the device database. The device database
stores the paths of its libraries (`libraries.db_path`) and of its files
(`storage.path`), and iOS gives the app a new data folder, with a new
name, when it is installed over itself, keeping the data. Absolute paths
would then all point to a folder that no longer exists.

- A path inside the data root is stored relative to it
  (`libraries/<id>/<device>/catalog.db`, `files/audio/ab/abcd...`); any other path
  stays absolute (a desktop `files_path` configured elsewhere). A relative
  text is joined to the root when read, an absolute one is read as it is.
  The conversion is done by `Storage` and the config store; the rest of
  the app only sees absolute paths. `imported_sources` is not converted:
  it records where the user's files were, outside the app.
- Every time the device database is opened, the rows of both tables whose
  absolute path is inside the current root are rewritten relative (one
  `UPDATE` each). It converts the rows written before this rule, and does
  nothing afterwards. A path left stale by an earlier move is not guessed
  at.
- Right after, the records of libraries whose database file does not exist
  are forgotten, with the active choice and the pending cover request if
  they pointed to it. Such a record is left by an interrupted creation or
  join (the record is written before the database) or by a stale path;
  the app could never open it, and would fall back to setup at every start
  with the record still there. As a safety net, the sweep of unused files
  also skips a library whose database file does not exist: it uses no file.

### Why storage and network are abstracted

Both are traits, owned by the crates that use them, with one implementation
per platform ([0002](0002-crate-layout.md), rule 6). There are two reasons:

1. **Tests.** The replication protocol and the transfer of files are tested
   against a simulated network and an in-memory storage, deterministically,
   without sockets or disks.
2. **Desktop and mobile genuinely differ.**
   - *Storage:* the app's folders are not in the same place on every
     platform (Android and iOS give each app private folders of their
     own). Every file the storage records is in them, so it is a real path
     on every platform. Reaching the user's music, which Android only
     gives through the Storage Access Framework or MediaStore
     (`content://` URIs, not paths), is the importer's job, and mobile
     does not import for now ([0006](0006-importing-files.md)).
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
- **Keeping references** (a count per blob, or one row per
  `(blob, library)`). Quicker to read, but the libraries change through
  sync without telling the device database, so it must be checked against
  them before deleting anyway.
- **The storage deciding on its own when to delete a file.** It would need
  to know about tracks, downloads and the user's choices, which are the
  app's.

## Consequences

- Target crates: `data/storage` (the `storage` table; `tape-storage`) and
  `tape-app`'s config store (the `libraries` table, still there). The
  catalog depends on neither; `tape-app` wires them together.
- Removing a library from a device: the app then asks the storage to
  delete the files no other library uses. The user's own files, from
  which imports were copied, are never touched.
  - It runs when the device leaves a library by itself
    ([0001](0001-operation-log-and-replication.md), `RemoveDevice`), after
    the library is forgotten and its database deleted, and not at any
    other time: a crash before it leaves files behind until a later leave.
  - It considers the `present` and `missing` rows, never the `downloading`
    ones. A row is deleted, with its file and thumbnails, only if no
    library still recorded on the device uses its blob, and only if its
    file is directly inside the app's own folders; any other row keeps its
    file and its row. If a recorded library cannot be opened or read,
    nothing is deleted.
  - The sources remembered for imports are not touched: one whose copy is
    gone is imported again.
- Whether a track's file is here, not here, or missing (was here, has
  disappeared) is a query on the storage, not a column of the library.
  Whether a peer has it is only known by asking ([0005](0005-downloads.md)).
- Storage operations that touch the disk can fail (a file deleted behind
  the app's back, a disk unplugged): the app is not alone on the disk.

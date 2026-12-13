# 0006. Importing files

- Status: Accepted; implemented on desktop
- Date: 2026-11-04

## Context

Importing turns music files the user already has into tracks of a library.
Until now the app recorded each file where it was (`origin = user` in the
device storage) and named it by the BLAKE3 hash of the whole file.

An audio file holds three things:

- **the sound**: the compressed audio (FLAC, MP3, AAC...);
- **what a player needs to read it**: sample rate, channels, a table of
  positions to seek, the encoder's delay and padding;
- **metadata**: title, artist, album, pictures, lyrics, ReplayGain, and
  anything a tagger wrote.

Only the first two are needed to play. The third is part of the file, so
of its hash: two copies of the same rip that differ by one tag were two
different blobs, and the app could never write a tag into a file without
changing its identity. Files left where they were could also be moved or
renamed by the user, and became `missing`.

Where metadata lives, per format:

| Format | Structure | Metadata |
|---|---|---|
| FLAC | `fLaC`, metadata blocks, audio frames | `VORBIS_COMMENT`, `PICTURE`, `PADDING`, `APPLICATION` blocks; sometimes a non-standard ID3 tag before `fLaC` |
| MP3 | a sequence of frames, no container | ID3v2 at the start; ID3v1 and APE at the end |
| M4A (AAC, ALAC) | nested boxes: `ftyp`, `moov` (index), `mdat` (audio) | `moov/udta/meta/ilst`; the index holds absolute file offsets (`stco`, `co64`) |
| WAV | RIFF chunks | `LIST/INFO` and `id3 ` chunks |

The scan was also slow. On a 13 GB folder of 467 tracks, on an SSD, listing
the files takes 10 ms and reading every byte once takes 11 s: the scan read
and hashed every file whole, one at a time. It also listed each file's
folder again to look for a cover, and opened and parsed files with an
embedded cover a second time to copy it. Hummingbird scans the same kind
of folder much faster because it reads only the tags (a few kilobytes per
file), with up to 16 files at a time, and skips files whose modification
time has not changed since the last scan.

## Decision

### 1. Files are copied, without their metadata

Importing a file writes a **normalized copy** of it into the app's folders:
the same audio, with the metadata removed. The blob id is the BLAKE3 hash
of that copy. The source file is read, never modified, moved or deleted.

What the copy keeps, per format:

| Format | Kept | Removed |
|---|---|---|
| FLAC | `fLaC`, `STREAMINFO`, `SEEKTABLE`, `CUESHEET`, the frames | every other block, and anything before `fLaC` |
| MP3 | the frames, including the first Xing/Info/LAME frame (gapless playback, seeking) | ID3v2, ID3v1, APE |
| M4A | `ftyp`, `moov` without `udta` (with its offsets corrected), `mdat`, always in that order | `udta`, `meta`, `free`/`skip`/`wide` boxes, with iTunes' gapless information (`iTunSMPB`, kept in `ilst`); the edit list (`elst`) that other encoders use stays |
| WAV | `RIFF` header, `fmt `, `fact` (compressed WAV), `data` | every other chunk |

Any other format is refused, with a message: the import reports it and
goes on with the next file. The format is told by the file's content, not
its extension.

Ogg (Vorbis or Opus) and Opus in MP4 are not supported: neither the desktop
player nor the measuring of the volume ([0007](0007-playback.md)) decodes
them, so their tracks would play on Android only. The audio formats known not to be supported (Ogg, Opus, WMA, AIFF,
WavPack, Monkey's Audio, Matroska, WebM, raw AAC) are told apart by their
extension when the folder is listed, before any file is opened: the
preview of the import says how many files will not be imported, by format,
and the import reports each of them.

A file is input nobody checked: a damaged or crafted one is refused, never
a crash. Every size read in a file is checked against the file before
anything is allocated from it (an MP4 `ftyp` over 4 KB, an index over
64 MB are refused), and an MP4 is only looked into along the boxes that
lead to its chunk tables (`moov/trak/mdia/minf/stbl`), so that nesting
boxes without end does not exhaust the stack.

Import requires a positive duration from the audio properties. If the
source probe cannot determine it, import probes the normalized copy. If
neither probe succeeds, import reports a failure for that file. Duration is
stored in whole seconds, with clips shorter than one second stored as one.

The library becomes the only place for a track's metadata. The tags are
read once, when the copy is made. Re-importing a file whose tags changed
gives the same blob, which the library already has: the tags are not read
again. An export, later, can write the library's metadata into a copy.

The importer stores one plain lyric and one timed lyric stream per track
when present. Line breaks, whitespace and Unicode are retained. The importer
skips decoded lyric fields that are empty or exceed the limits in
[0001](0001-operation-log-and-replication.md), plain lyrics containing NULs,
and invalid timed cues. Lofty may fail to decode the entire tag when a
plain ID3 lyrics frame has invalid text encoding. It can also stop reading
UTF-16 lyrics at a NUL before the importer can validate the field. The audio
can still be imported.

The cover is the front picture embedded in the file, or else the first
embedded picture, or else an image file next to it (`cover`, `folder`,
`front`, `album`, `artwork`). It is stored as its own blob, unchanged, as today.

The copy must play: every format is tested on real files, and the result is
decoded in the tests. Two files that differ only by their metadata give the
same copy.

The same file and the same app version always give the same copy.
Different versions of the app may not (a normalizer fixed or improved):
the worst case is the same track imported twice under two blobs, never an
error, because a device receiving a file checks the hash of the bytes it
receives and does not need to know how they were made.

### 2. Importing is optional: a service the app may be given

Desktop imports, mobile does not (for now). The app receives platform
services when it starts (`TapeAppServices`); the importer is one of them,
and may be absent:

```rust
pub struct TapeAppServices {
    pub library_storage: Arc<dyn LibraryStorageService>,
    pub device_name: Arc<dyn DeviceNameProvider>,
    pub notifications: Arc<dyn Notifications>,
    pub player: Arc<dyn PlayerFactory>,
    pub importer: Option<Arc<dyn Importer>>,
}
```

- `apps/desktop` gives one, built on `tape-import-export`.
- `tape-mobile` gives `None`. `tape-app` does not depend on
  `tape-import-export` or `lofty`, so they are not compiled for mobile.
- The views say whether this device can import (`can_import`), and the
  UI shows the import button only then. Without an importer, the import
  command fails with "importing is not available on this device".

### 3. The trait

`Importer` is owned by `tape-app` (its data types, `Source`, `Prepared` and
`PreparedFile`, are in `tape-core::import`). It turns a user's file into a
normalized copy and the fields of a track. It does not touch the
databases, the operations or the network.

```rust
/// What a device that can import gives the app. Both calls are slow (disk,
/// CPU): the app makes them on threads of their own.
pub trait Importer: Send + Sync {
    /// The files under `root` that may be audio, sorted by path, each
    /// with its size, modification time and the cover image of its
    /// folder, if any. Opens no file: one walk of the folders.
    fn list(&self, root: &Path) -> Result<Vec<Source>, ImportError>;

    /// Reads `source` (without changing it) and writes its normalized
    /// copy, and its cover if any, into `scratch`.
    fn prepare(&self, source: &Source, scratch: &Path) -> Result<Prepared, ImportError>;
}

pub struct Source {
    pub path: PathBuf,
    pub size: u64,
    pub modified: SystemTime,
    /// An image file in the same folder (`cover.jpg`, `folder.png`...).
    pub folder_cover: Option<PathBuf>,
}

pub struct Prepared {
    /// The fields of `RegisterTrack`, read from the audio properties and tags. `track.blob` and
    /// `track.size` are `audio`'s.
    pub track: NewTrack,
    pub audio: PreparedFile,
    pub cover: Option<PreparedFile>,
}

pub struct PreparedFile {
    /// In `scratch`: the app moves it into place or deletes it.
    pub path: PathBuf,
    /// The BLAKE3 hash of the bytes at `path`.
    pub blob: BlobId,
    pub size: u64,
    /// "flac", "mp3", "m4a", "wav"; "jpg", "png", "gif", "webp".
    pub extension: &'static str,
}
```

`prepare` never decodes the audio. It reads the source's ReplayGain track gain
tag as a loudness (`NewTrack::loudness`, `None` without one), registered with
the track: see [0007](0007-playback.md), "Volume normalization".

One file per call: the app decides how many files are prepared at a time,
shows the progress, stops when asked, and goes on after a file that fails.

`scratch` is a folder of the app's on the same disk as its files
(`files/import/`): moving a copy into place is a rename, so a file is never
seen half written at its place. It is emptied when the app starts.

### 4. What the app does with each prepared file

1. **The library already has a track with this blob, and the file is
   present here**: the copy is deleted ("already in the library").
2. **The library has the track, but the file is not here** (imported by
   another device and not downloaded, or `missing`): the copy is moved
   into place and recorded `present`. The import serves as a download.
   If the file is being downloaded, the download goes on and the copy is
   deleted.
3. **A new file**: its `storage` row is reserved (`downloading`: not to
   be read), the copy is renamed to its place (`audio/ab/<blob>.<extension>`, `ab` the first two characters of the blob),
   and the row becomes `present`. Same for the cover. Its track joins the
   arrivals.

Tracks are written with the files that arrived, in one transaction: their
`RegisterTrack` (each with its cover), the `AcquiredFiles` of their files,
and `on_device` ([0005](0005-downloads.md), section 3, "Arrivals"). The
import writes them when 900 files wait, 128 seconds after the first, and at
its end: they appear in the library in steps while the import runs, an
imported track is never there without its file on this device, and a crash
loses at most the tracks not written yet, never a cover alone. A file is in
place before its track is written, unless a download of the same blob is
running, which then brings it: after a crash, at worst a file is in place
without a track, and the next import of that file finds it there. The
progress counts each track when its file is placed.

Placing a file (row reserved, file renamed, row `present`) runs on a task
of its own, which the session ending does not cut. A crash in between
leaves a `downloading` row: at the next start, the downloads settle it
(kept if the file is whole, forgotten otherwise), or the app does when the
network is off and there are no downloads. Otherwise the next import would
take that row for a running download and drop its copy.

Two sources giving the same blob in one import make one track.

### 5. Speed

The copy has a floor: the first import of a file reads all of it and writes
all of it. On the folder measured above, that is at least the 11 s of
reading. What can be fast is everything else:

- **Listing**: one walk of the folders, which also finds each folder's
  cover once, instead of once per file. No file is opened. Links are
  followed (a loop is skipped), folders that cannot be read are skipped.
- **One read of each source**: the normalized copy is hashed as it is
  written, not read again afterwards.
- **Several files at a time**: up to the number of cores minus one,
  at most 16 (as Hummingbird), to use a fast disk fully.
- **Tracks appear as they come** (section 4), instead of after a scan of
  the whole folder.
- **An already imported file is skipped without being opened.** The device
  database keeps, for each imported source, its path, size, modification
  time and blob:

  ```sql
  CREATE TABLE imported_sources (
      path     TEXT PRIMARY KEY,
      size     INTEGER NOT NULL,
      modified INTEGER NOT NULL,  -- nanoseconds since 1970
      blob_id  TEXT NOT NULL
  );
  ```

  A source whose size and modification time are unchanged, whose blob is
  `present` here, and which the library has a track for, is skipped.
  Importing again a folder already imported costs a listing and nothing
  more. The table is the device's, like `storage`: a library knows nothing
  of the paths it was imported from.

### 6. Nothing waits for an import

An import is a background task of the app. Nothing waits for it: not the
UI, not sync, not playback.

- The import command returns at once. The UI follows the import through a
  `watch` channel (listed, prepared, already there, failed), as it follows
  downloads, and can cancel it at any time.
- One import runs at a time; another one asked for waits its turn.
- Each `prepare` runs in a `spawn_blocking` of its own, doing all its file
  work with `std::fs` inside. The importer never uses `tokio::fs`, which
  makes every read a `spawn_blocking` of its own (see Tokio's [Tuning
  your file IO](https://docs.rs/tokio/1.53.1/tokio/fs/index.html#tuning-your-file-io)).
- At most cores − 1 files are prepared at a time (16 at most), so that
  playback and the UI keep a core.
- The library is written by a transaction every 900 tracks or 128 seconds:
  browsing and sync go on between two.

### 7. The device storage

Every file the storage records is now in the app's folders. Its `origin`
column, which told the user's files (imported in place) from the app's,
is removed.

### Exporting the library

Desktop can export the library to a chosen folder through the same optional
importer service. The app snapshots current metadata and tag order and locates
local files. The platform importer receives the whole export snapshot; it owns
`Artist/Album/tracks`, safe filenames, numbered collisions, audio tagging and
M3U8 writing, and reports progress after each copied, skipped or failed track.
`Artist` is the album credit: the album artist, else the first artist. The artist tags
read and written are in [0017](0017-track-artists.md), "Files".
Only catalog metadata and available artwork are written, not internal search
sort keys. A track's loudness is written as its ReplayGain track gain
(gain = −18 − loudness, in dB), which an import of the export reads back
([0007](0007-playback.md), "Volume normalization"). Missing audio is reported.
Every tag becomes a relative M3U8 playlist, including empty tags. In the structured layout
each artist's photos on this device are copied as `<Artist>/artist.<ext>` and
`<Artist>/banner.<ext>`; an import sets them on the artist its folder name matches.

| Audio | Plain lyrics | Timed lyrics |
|---|---|---|
| MP3 | ID3v2 USLT | ID3v2 SYLT, milliseconds or MPEG frame indices |
| WAV | USLT in a RIFF ID3v2 chunk | SYLT in that chunk, milliseconds |
| FLAC | Vorbis comment `LYRICS` | — |
| M4A (AAC or ALAC) | MP4 `©lyr` | — |

ID3 exports use v2.4 and the unspecified language code `und`. Tape keeps the
first usable lyric in each category. Language codes, descriptions and
alternative versions are discarded. Text containing LRC timecodes stays as
text. LRC sidecars and MP4 timed text tracks are outside this flow.

Sources remain unchanged. Existing files are never replaced: repeated exports
create numbered copies. Folder components cannot be symlinks, and exporting
inside the app's file storage is refused. Export runs on a blocking worker.

### Importing playlists

`scan(root)` extends the audio-only `list(root)` with local M3U/M3U8
playlists and their referenced audio. Playlist parsing belongs to
`tape-import-export`; the optional importer trait returns an `ImportPlan`
from `tape-core` so mobile does not acquire an audio-import dependency.
The desktop picker accepts either files or folders, including empty playlists.

Playlists are bounded UTF-8 text (8 MiB, 200,000 lines), with BOM and CRLF
accepted. `#PLAYLIST:` supplies the tag's name when present; otherwise the
filename stem does. Relative paths resolve against the playlist's folder;
absolute local paths are accepted. URLs and nested playlists are reported and
skipped, without network access or recursive playlist traversal.

After its audio batches finish, the app resolves successful and cached source
paths to catalog tracks and creates or reuses each named tag, including empty
tags. Reimporting does not duplicate tags. Playlist members follow the file's
order (repeated references become one membership); unrelated existing members
stay tagged. Missing/malformed references appear in import problems. Cancelling
keeps completed audio batches and stops applying remaining playlists.

## Alternatives considered

- **Copying files as they are, hashing the whole file** (today's blob id).
  Simplest, but the same rip with different tags gives two blobs, and the
  app could never write a tag into a file.
- **Hashing only the audio part, storing the file as it is.** A device
  receiving a file would have to find the audio part in it to check it:
  the protocol would depend on a parser of every format, on every
  platform.
- **Leaving files where they are** (the previous design). The library
  depended on folders the user moves, renames and empties.
- **A Cargo feature for importing**, instead of an optional service. The
  app would exist in two versions, each to build and test. With a service,
  its code is the same everywhere, and its tests use a fake importer
  instead of audio files.
- **The trait in `tape-import-export`.** `tape-app` would depend on it, and
  `lofty` would be compiled for mobile.
- **One call for a whole folder.** The importer would have to report
  progress, stop when asked and handle failures itself; the app does it
  once for every platform.
- **Keeping ReplayGain in the copy.** It changes the playback volume, but
  it is metadata a tagger rewrites, so it would make two blobs of one
  rip. Removed for now (open questions).

## Open questions

- **More formats**: Ogg, Opus, AIFF, WavPack, Monkey's Audio... Refused for now.
- **Lyrics**, removed with the rest: a field of the track later, maybe.
- **Several covers per album**: only one is kept per track.

Checking what was imported (albums without a cover, a title holding the
artist, duplicates...) is not the import's job. It will be a crate of its
own, which analyses the whole library, whichever device imported each
track, and proposes edits: a decision of its own, later. The import stays
one file at a time.

## Consequences

- `tape-import-export` depends on `tape-core` only (plus `lofty`, `blake3`,
  `walkdir`). `apps/desktop` depends on it and adapts it to the trait.
  `tape-app` depends on neither `tape-import-export` nor `lofty`.
- `tape-storage`: the `origin` column is removed, with `Origin`. The
  device database also gets `imported_sources`. Local data is recreated
  rather than migrated.
- The import is one streaming run with progress (listed, prepared,
  already there, failed), instead of a scan then a commit.
- Tests:
  - `tape-import-export`: per format, on real files: two files differing only by
    their tags give the same copy; the copy of a copy is the same copy;
    the copy decodes; a file in an unknown format is refused; a file
    whose extension lies is told by its content.
  - `tape-import-export`, on crafted files: boxes nested without end, a huge
    `ftyp`, a WAV without its last padding byte.
  - `tape-app`, with `tape-import-export` behind the trait: a `missing` file put
    back, a source skipped by `imported_sources` and one re-read because
    its modification time changed, files refused and reported, rows left
    `downloading` settled at start without network, and no import
    without an importer.
  - `tape-catalog`: tracks and their covers written together.

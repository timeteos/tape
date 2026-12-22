# `tape-import-export`

Importing files ([ADR 0006](../../../docs/decisions/0006-importing-files.md)),
via the shared `FileImporter` on desktop and mobile. Nothing here touches a database or the network.

- `scan(roots)`: audio sources with their sizes, modification times and folder
  covers, plus M3U/M3U8 playlists and their local
  referenced audio files. Audio files of a format that cannot be imported
  (Opus, WMA...), told by their extension, are listed apart with the
  format's name, so the user is told before importing. Reports malformed
  playlists and unavailable/remote references while keeping the rest of
  the import usable. Playlist names come
  from `#PLAYLIST:` or the filename; playlist entries never recurse.
- `prepare(source, scratch)`: reads the source without changing it and
  writes into `scratch` its normalized copy (its audio, without its
  metadata), hashed as it is written, and its cover; returns them with the
  track metadata and required duration, read with `lofty`, and the loudness
  the source's ReplayGain track gain tag says (`None` without one; `prepare`
  never decodes the audio).
- `measure(path)`: the integrated loudness of an audio file (`ebur128` over
  symphonia's decoding), for the app's background measuring: `Ok(None)` for
  damaged audio and silence, `Err` when
  the file cannot be opened or read.
- `waveform(path, bars)`: how loud an audio file is along its length, in
  `bars` values from 0 to 255 (the loudest 50 ms window of each stretch,
  255 for the loudest of the file), for the duels' players.
- `export(folder, tracks, playlists, artists, layout, progress)`: writes a catalog snapshot into
  artist/album folders, tags copies of the stored audio, and creates M3U8
  playlists.
  With the structured layout, `artists` photos are copied as
  `<Artist>/artist.<ext>` and `<Artist>/banner.<ext>`; `scan` finds them again in
  `ImportPlan::artist_images`. This crate owns the layout, safe names, collision numbering and
  progress; no existing file is replaced. Formats are detected from content,
  including extensionless stored files.
- `export_track(audio, folder, stem, tags)`: one such tagged copy, for sharing
  tracks one at a time (ADR 0019).

## Artist tags

A track has up to eight artists, each with an optional sort name
([ADR 0017](../../../docs/decisions/0017-track-artists.md), "Files"). `prepare` reads, in
order: the values of `ARTISTS` with the sort names of `ARTISTSSORT` at the same positions;
several `ARTIST` values; one `ARTIST` split at " feat. ", " ft. " and " featuring " (any
case, nothing else). With one artist, `ARTISTSORT` is its sort name. Names past the eighth
are logged and dropped. A file with no artist but an album artist has the album artist as
its artist.

`export` writes `ARTIST` (the joined text; nothing for no artist), `ARTISTS` (one value
per artist, from two), `ARTISTSORT` (one artist with a sort name) or `ARTISTSSORT` (several
artists, one with a sort name: one value per artist, a space for one without, because
lofty drops empty Vorbis values). lofty has no key for `ARTISTSSORT`: it is a Vorbis comment
(FLAC), a `TXXX` frame with the values NUL-separated (MP3, WAV) and an iTunes freeform atom
`----:com.apple.iTunes:ARTISTSSORT` (MP4), read and written in the format's own tag.
Folders are named after the album credit: the album artist, else the first artist.

## Normalized copies

One module per format in `src/formats/`: FLAC, MP3, MP4 (AAC, ALAC), WAV. What each keeps and drops is in the ADR, section 1.
The format is told by the content; any other is refused as `Unsupported`,
a damaged file as `Failed`, never a panic.

## Tests

- `src/formats/tests.rs`: on `tests/fixtures/` (one second of sine per
  format, made by `tests/fixtures/make.sh` with ffmpeg), tagged at test
  time as a tagger would: the same copy whatever the tags, no tag left,
  the copy decodes (symphonia, and ffmpeg when installed); crafted files
  refused.
- `tests/import.rs`: `list` and `prepare`.
- `tests/playlists.rs`: bounded UTF-8 playlist parsing and local discovery.
- `tests/export.rs`: each format's stored copy, folder layout, playlists, missing files and collisions.
- `examples/import_folder.rs`: makes the copies of a real folder and says
  how long it took and what was refused.

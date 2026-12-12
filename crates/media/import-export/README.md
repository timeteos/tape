# `tape-import-export`

Importing files ([ADR 0006](../../../docs/decisions/0006-importing-files.md)),
desktop only: the desktop app adapts these functions to the app's
`Importer` trait. Nothing here touches a database or the network.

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
- `export(folder, tracks, playlists, artists, layout, progress)`: writes a catalog snapshot into
  artist/album folders, tags copies of the stored audio, and creates M3U8
  playlists. With the structured layout, `artists` photos are copied as
  `<Artist>/artist.<ext>` and `<Artist>/banner.<ext>`; `scan` finds them again in
  `ImportPlan::artist_images`. This crate owns the layout, safe names, collision numbering and
  progress; no existing file is replaced. Formats are detected from content,
  including extensionless stored files.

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

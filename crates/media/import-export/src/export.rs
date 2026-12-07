//! Exporting a library snapshot: audio copies with current metadata, organized
//! into artist/album folders, plus relative M3U8 tag playlists. Stored files are
//! only read, and existing files are never replaced.

use std::collections::HashMap;
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufReader, Write};
use std::path::{Path, PathBuf};

use lofty::TextEncoding;
use lofty::config::WriteOptions;
use lofty::file::FileType;
use lofty::id3::v2::{
    BinaryFrame, Frame, Id3v2Tag, SyncTextContentType, SynchronizedTextFrame, TimestampFormat,
};
use lofty::picture::{Picture, PictureType};
use lofty::prelude::{Accessor, TagExt};
use lofty::probe::Probe;
use lofty::tag::{ItemKey, ItemValue, Tag, TagItem, TagType};
use tape_core::TrackId;
use tape_core::import::{
    ExportPhase, ExportPlaylist, ExportProgress, ExportReport, ExportTags, ExportTrack, ImportError,
};
use tape_core::lyrics::LyricTimeUnit;

/// Copies `audio` to `dir/stem.ext` (the extension told by its content),
/// or `dir/stem (2).ext`, `(3)`... when that name is taken, and writes
/// `tags` into the copy. Returns the copy's path.
fn export_track(
    audio: &Path,
    dir: &Path,
    stem: &str,
    tags: &ExportTags,
) -> Result<PathBuf, ImportError> {
    let probe = Probe::open(audio).map_err(|error| failed(audio, error))?;
    let file_type = probe
        .guess_file_type()
        .map_err(|error| failed(audio, error))?
        .file_type();
    let unsupported = || ImportError::Unsupported(audio.display().to_string());
    let file_type = file_type.ok_or_else(unsupported)?;
    let extension = match file_type {
        FileType::Flac => crate::Format::Flac,
        FileType::Mpeg => crate::Format::Mp3,
        FileType::Mp4 => crate::Format::Mp4,
        FileType::Wav => crate::Format::Wav,
        _ => return Err(unsupported()),
    };

    let (path, mut out) = create_new(dir, stem, extension.extension())?;
    let copied = File::open(audio)
        .and_then(|input| io::copy(&mut BufReader::new(input), &mut out))
        .map(|_| ())
        .map_err(|error| failed(audio, error))
        .and_then(|()| write_tags(&path, file_type, tags));
    if let Err(error) = copied {
        // Only ever the file created above.
        let _ = fs::remove_file(&path);
        return Err(error);
    }
    Ok(path)
}

/// A new file at `dir/stem.ext`, or at the first free numbered name.
fn create_new(dir: &Path, stem: &str, extension: &str) -> Result<(PathBuf, File), ImportError> {
    for n in 1.. {
        let stem = numbered_stem(stem, n);
        let path = dir.join(format!("{stem}.{extension}"));
        match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(file) => return Ok((path, file)),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(failed(&path, error)),
        }
    }
    unreachable!()
}

fn numbered_stem(stem: &str, number: usize) -> String {
    if number == 1 {
        stem.to_owned()
    } else {
        format!("{stem} ({number})")
    }
}

fn write_tags(path: &Path, file_type: FileType, fields: &ExportTags) -> Result<(), ImportError> {
    let mut tag = Tag::new(file_type.primary_tag_type());
    tag.set_title(fields.title.clone());
    tag.set_artist(fields.artist.clone());
    if let Some(album) = &fields.album {
        tag.set_album(album.clone());
    }
    if let Some(album_artist) = &fields.album_artist {
        tag.insert_text(ItemKey::AlbumArtist, album_artist.clone());
    }
    if let Some(name) = &fields.artist_sort_name {
        tag.insert_text(ItemKey::TrackArtistSortOrder, name.clone());
    }
    if let Some(name) = &fields.album_artist_sort_name {
        tag.insert_text(ItemKey::AlbumArtistSortOrder, name.clone());
    }
    if let Some(number) = fields.track_number {
        tag.set_track(number);
    }
    if let Some(number) = fields.disc_number {
        tag.set_disk(number);
    }
    if let Some(year) = fields.year.and_then(|year| u16::try_from(year).ok()) {
        tag.set_date(lofty::tag::items::Timestamp {
            year,
            ..Default::default()
        });
    }
    if let Some(lyrics) = &fields.lyrics {
        if tag.tag_type() == TagType::Id3v2 {
            let mut item = TagItem::new(ItemKey::UnsyncLyrics, ItemValue::Text(lyrics.clone()));
            item.set_lang(*b"und");
            tag.insert(item);
        } else {
            tag.insert_text(ItemKey::Lyrics, lyrics.clone());
        }
    }
    if let Some(cover) = &fields.cover {
        // A cover that cannot be read leaves the copy without one.
        if let Ok(mut picture) = File::open(cover)
            .map_err(|_| ())
            .and_then(|file| Picture::from_reader(&mut BufReader::new(file)).map_err(|_| ()))
        {
            picture.set_pic_type(PictureType::CoverFront);
            tag.push_picture(picture);
        }
    }
    let options = WriteOptions::default();
    if let Some(lyrics) = &fields.timed_lyrics {
        let timestamp_format = match (file_type, lyrics.unit) {
            (FileType::Mpeg, LyricTimeUnit::MpegFrames) => Some(TimestampFormat::MPEG),
            (FileType::Mpeg | FileType::Wav, LyricTimeUnit::Milliseconds) => {
                Some(TimestampFormat::MS)
            }
            _ => None,
        };
        if let Some(timestamp_format) = timestamp_format {
            let frame = SynchronizedTextFrame::new(
                TextEncoding::UTF8,
                *b"und",
                timestamp_format,
                SyncTextContentType::Lyrics,
                None,
                lyrics
                    .cues
                    .iter()
                    .map(|cue| (cue.timestamp, cue.text.clone()))
                    .collect(),
            );
            let bytes = frame
                .as_bytes(options)
                .map_err(|error| failed(path, error))?;
            let mut tag = Id3v2Tag::from(tag);
            tag.insert(Frame::Binary(BinaryFrame::new(
                frame.id().into_owned(),
                bytes,
            )));
            return tag
                .save_to_path(path, options)
                .map_err(|error| failed(path, error));
        }
    }
    tag.save_to_path(path, options)
        .map_err(|error| failed(path, error))
}

fn failed(path: &Path, error: impl std::fmt::Display) -> ImportError {
    ImportError::Failed(format!("{}: {error}", path.display()))
}

/// Writes a library snapshot into artist/album folders and ordered M3U8 playlists.
/// Missing audio is reported; existing files and symlinked directories are never used.
pub fn export(
    folder: &Path,
    tracks: Vec<ExportTrack>,
    playlists: Vec<ExportPlaylist>,
    progress: &dyn Fn(ExportProgress),
) -> Result<ExportReport, ImportError> {
    if !folder.is_dir() {
        return Err(failed(folder, "not a folder"));
    }
    let mut current = ExportProgress {
        phase: ExportPhase::Tracks,
        processed: 0,
        total: tracks.len(),
    };
    progress(current);
    let mut report = ExportReport::default();
    let mut copied: HashMap<TrackId, (PathBuf, ExportTags, u32)> = HashMap::new();
    for track in tracks {
        let tags = track.tags;
        if let Some(audio) = track.audio {
            let artist = tags.album_artist.as_deref().unwrap_or(&tags.artist);
            let relative = Path::new(&safe_name(artist, "Unknown Artist")).join(safe_name(
                tags.album.as_deref().unwrap_or(""),
                "Unknown Album",
            ));
            let dir = folder.join(&relative);
            let result = create_export_dirs(folder, &relative)
                .map_err(|error| failed(&dir, error))
                .and_then(|()| export_track(&audio, &dir, &file_stem(&tags), &tags));
            match result {
                Ok(path) => {
                    let name = path.file_name().map(PathBuf::from).unwrap_or_default();
                    copied.insert(
                        track.id,
                        (relative.join(name), tags, track.duration_seconds),
                    );
                    report.exported += 1;
                }
                Err(error) => report.failed.push(format!("{}: {error}", label(&tags))),
            }
        } else {
            report.missing.push(label(&tags));
        }
        current.processed += 1;
        progress(current);
    }
    current.phase = ExportPhase::Playlists;
    progress(current);
    for playlist in playlists {
        let mut entries = String::new();
        for (path, tags, seconds) in playlist.tracks.iter().filter_map(|id| copied.get(id)) {
            let path: Vec<_> = path.iter().map(|part| part.to_string_lossy()).collect();
            entries.push_str(&format!(
                "#EXTINF:{seconds},{}\n./{}\n",
                one_line(&label(tags)),
                path.join("/")
            ));
        }
        if let Err(error) = write_playlist(folder, &playlist, &entries, &mut report) {
            report
                .failed
                .push(format!("Playlist {}: {error}", playlist.name));
        }
    }
    Ok(report)
}

/// Create only real directories beneath the selected root. Existing symlinks
/// must not redirect exported audio outside that folder.
fn create_export_dirs(root: &Path, relative: &Path) -> io::Result<()> {
    let mut path = root.to_path_buf();
    for component in relative.components() {
        path.push(component);
        match fs::create_dir(&path) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                if !fs::symlink_metadata(&path)?.file_type().is_dir() {
                    return Err(io::Error::other(
                        "Export path contains a symlink or non-directory",
                    ));
                }
            }
            Err(error) => return Err(error),
        }
    }
    Ok(())
}

/// `NN Title`, `D-NN Title` past the first disc, or `Title` without a
/// track number.
fn file_stem(track: &ExportTags) -> String {
    let title = safe_name(&track.title, "Unknown Title");
    match (
        track.disc_number.filter(|disc| *disc > 1),
        track.track_number,
    ) {
        (Some(disc), Some(number)) => format!("{disc}-{number:02} {title}"),
        (None, Some(number)) => format!("{number:02} {title}"),
        (_, None) => title,
    }
}

fn label(track: &ExportTags) -> String {
    format!("{} – {}", track.artist, track.title)
}

fn one_line(text: &str) -> String {
    text.replace(char::is_control, " ")
}

/// `name` as a file or folder name on any system: no separator, no
/// character Windows refuses, no leading dot, at most 120 bytes; `fallback`
/// when nothing is left.
fn safe_name(name: &str, fallback: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| {
            if c.is_control() || r#"/\:*?"<>|"#.contains(c) {
                '_'
            } else {
                c
            }
        })
        .collect();
    let mut short = String::new();
    for c in cleaned
        .trim_matches(|c: char| c == '.' || c.is_whitespace())
        .chars()
    {
        if short.len() + c.len_utf8() > 120 {
            break;
        }
        short.push(c);
    }
    let short = short.trim_end_matches(|c: char| c == '.' || c.is_whitespace());
    if short.is_empty() {
        return fallback.to_owned();
    }
    let base = short
        .split('.')
        .next()
        .unwrap_or(short)
        .to_ascii_uppercase();
    let reserved = matches!(base.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (base.len() == 4
            && (base.starts_with("COM") || base.starts_with("LPT"))
            && base.as_bytes()[3].is_ascii_digit());
    if reserved {
        format!("_{short}")
    } else {
        short.to_owned()
    }
}

/// A playlist and its artwork share the same numbered stem.
fn write_playlist(
    dir: &Path,
    playlist: &ExportPlaylist,
    entries: &str,
    report: &mut ExportReport,
) -> Result<(), ImportError> {
    let stem = safe_name(&playlist.name, "Playlist");
    for n in 1.. {
        let stem = numbered_stem(&stem, n);
        let artwork_name = format!("tag_{stem}.jpg");
        let artwork = dir.join(&artwork_name);
        match artwork.symlink_metadata() {
            Ok(_) => continue,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(failed(&artwork, error)),
        }
        let path = dir.join(format!("{stem}.m3u8"));
        let mut file = match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(failed(&path, error)),
        };
        let artwork_written =
            playlist.image.as_deref().is_some_and(|source| {
                match write_tag_artwork(source, &artwork) {
                    Ok(()) => true,
                    Err(error) => {
                        report.failed.push(format!("Tag image: {error}"));
                        false
                    }
                }
            });
        let mut header = format!("#EXTM3U\n#PLAYLIST:{}\n", one_line(&playlist.name));
        if let Some(description) = &playlist.description {
            header.push_str(&format!("#TAPE-DESCRIPTION:{}\n", one_line(description)));
        }
        if artwork_written {
            header.push_str(&format!("#TAPE-IMAGE:{artwork_name}\n"));
        }
        let written = file
            .write_all(header.as_bytes())
            .and_then(|()| file.write_all(entries.as_bytes()));
        if let Err(error) = written {
            if artwork_written {
                let _ = fs::remove_file(&artwork);
            }
            drop(file);
            let _ = fs::remove_file(&path);
            return Err(failed(&path, error));
        }
        report.playlists += 1;
        return Ok(());
    }
    unreachable!()
}

fn write_tag_artwork(source: &Path, path: &Path) -> Result<(), ImportError> {
    let (bytes, extension, image) =
        crate::prepare::read_artwork(source).map_err(|error| failed(source, error))?;
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|error| failed(path, error))?;
    let result = if extension == "jpg" {
        file.write_all(&bytes).map_err(image::ImageError::from)
    } else {
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut file, 85)
            .encode_image(&image.into_rgb8())
    };
    let result = result.map_err(|error| failed(path, error)).and_then(|()| {
        let len = file.metadata().map_err(|error| failed(path, error))?.len();
        if len > crate::prepare::MAX_COVER {
            return Err(failed(path, "JPEG exceeds the 32 MiB import limit"));
        }
        Ok(())
    });
    if let Err(error) = result {
        drop(file);
        let _ = fs::remove_file(path);
        return Err(error);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::safe_name;

    #[cfg(unix)]
    #[test]
    fn directory_symlinks_cannot_redirect_export() {
        let root = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        std::os::unix::fs::symlink(outside.path(), root.path().join("Artist")).unwrap();
        assert!(
            super::create_export_dirs(root.path(), std::path::Path::new("Artist/Album")).is_err()
        );
        assert!(!outside.path().join("Album").exists());
    }

    #[test]
    fn safe_name_keeps_names_portable() {
        assert_eq!(safe_name("AC/DC", "x"), "AC_DC");
        assert_eq!(
            safe_name("What?: \"Live\" <1>|*", "x"),
            "What__ _Live_ _1___"
        );
        assert_eq!(safe_name("  ..  ", "Unknown Album"), "Unknown Album");
        assert_eq!(safe_name("..hidden.", "x"), "hidden");
        assert_eq!(safe_name("con", "x"), "_con");
        assert_eq!(safe_name("Com1.live", "x"), "_Com1.live");
        assert_eq!(safe_name("Console", "x"), "Console");
        assert_eq!(safe_name(&"é".repeat(100), "x").len(), 120);
    }
}

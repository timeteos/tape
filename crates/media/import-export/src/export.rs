//! Exporting a library snapshot: audio copies with current metadata, organized
//! into artist/album folders, plus relative M3U8 tag playlists. Stored files are
//! only read, and existing files are never replaced.

use std::collections::{HashMap, HashSet};
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufReader, Write};
use std::path::{Path, PathBuf};

use lofty::TextEncoding;
use lofty::config::WriteOptions;
use lofty::file::FileType;
use lofty::id3::v2::{
    BinaryFrame, ExtendedTextFrame, Frame, Id3v2Tag, SyncTextContentType, SynchronizedTextFrame,
    TimestampFormat,
};
use lofty::mp4::{Atom, AtomData, Ilst};
use lofty::ogg::tag::VorbisComments;
use lofty::picture::{Picture, PictureType};
use lofty::prelude::{Accessor, TagExt};
use lofty::probe::Probe;
use lofty::tag::{ItemKey, ItemValue, Tag, TagItem, TagType};
use tape_core::TrackId;
use tape_core::import::{
    ArtistImageKind, ExportArtist, ExportLayout, ExportPhase, ExportPlaylist, ExportProgress,
    ExportReport, ExportTags, ExportTrack, ImportError, file_name as safe_name,
};
use tape_core::lyrics::LyricTimeUnit;

use crate::tags::{ARTISTS_SORT, mp4_artists_sort};

/// Copies `audio` to `dir/stem.ext` (the extension told by its content),
/// or `dir/stem (2).ext`, `(3)`... when that name is taken, and writes
/// `tags` into the copy. Returns the copy's path.
pub fn export_track(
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
    let artists = &fields.artists;
    if !artists.is_empty() {
        tag.set_artist(artists.display());
    }
    // Always one value per artist: a single artist named "A feat. B" would
    // be split again by the import of `ARTIST` alone.
    for name in artists.names() {
        tag.push(TagItem::new(
            ItemKey::TrackArtists,
            ItemValue::Text(name.to_owned()),
        ));
    }
    if let [only] = artists.as_slice()
        && let Some(name) = &only.sort_name
    {
        tag.insert_text(ItemKey::TrackArtistSortOrder, name.clone());
    }
    // One value per artist, a space for those without a sort name: lofty
    // drops empty Vorbis values, which would shift the others.
    let mut artists_sort = Vec::new();
    if artists.iter().any(|artist| artist.sort_name.is_some()) {
        artists_sort = artists
            .iter()
            .map(|artist| artist.sort_name.clone().unwrap_or_else(|| " ".to_owned()))
            .collect();
    }
    if let Some(album) = &fields.album {
        tag.set_album(album.clone());
    }
    if let Some(album_artist) = &fields.album_artist {
        tag.insert_text(ItemKey::AlbumArtist, album_artist.clone());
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
    if let Some(loudness) = fields.loudness {
        tag.insert_text(
            ItemKey::ReplayGainTrackGain,
            format!("{:.2} dB", loudness.replay_gain()),
        );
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
    let mut sylt = None;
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
            sylt = Some(Frame::Binary(BinaryFrame::new(
                frame.id().into_owned(),
                bytes,
            )));
        }
    }
    // lofty has no key for ARTISTSSORT: it goes into the format's own tag.
    let saved = match tag.tag_type() {
        TagType::Id3v2 => {
            let mut tag = Id3v2Tag::from(tag);
            if !artists_sort.is_empty() {
                tag.insert(Frame::UserText(ExtendedTextFrame::new(
                    TextEncoding::UTF8,
                    ARTISTS_SORT,
                    artists_sort.join("\0"),
                )));
            }
            if let Some(sylt) = sylt {
                tag.insert(sylt);
            }
            tag.save_to_path(path, options)
        }
        TagType::VorbisComments => {
            let mut tag = VorbisComments::from(tag);
            for sort in artists_sort {
                tag.push(ARTISTS_SORT.to_owned(), sort);
            }
            tag.save_to_path(path, options)
        }
        TagType::Mp4Ilst => {
            let mut tag = Ilst::from(tag);
            let data = artists_sort.into_iter().map(AtomData::UTF8).collect();
            if let Some(atom) = Atom::from_collection(mp4_artists_sort(), data) {
                tag.insert(atom);
            }
            tag.save_to_path(path, options)
        }
        _ => tag.save_to_path(path, options),
    };
    saved.map_err(|error| failed(path, error))
}

fn failed(path: &Path, error: impl std::fmt::Display) -> ImportError {
    ImportError::Failed(format!("{}: {error}", path.display()))
}

/// Writes exported tracks and playlists into `folder` using `layout`.
/// Missing audio is reported; existing files and symlinked directories are never used.
pub fn export(
    folder: &Path,
    tracks: Vec<ExportTrack>,
    playlists: Vec<ExportPlaylist>,
    artists: Vec<ExportArtist>,
    layout: ExportLayout,
    progress: &dyn Fn(ExportProgress),
) -> Result<ExportReport, ImportError> {
    if !folder.is_dir() {
        return Err(failed(folder, "not a folder"));
    }
    if layout == ExportLayout::TagFolder {
        let name = playlists
            .first()
            .map(|playlist| playlist.name.as_str())
            .unwrap_or("Playlist");
        let tag_dir = create_unique_dir(folder, &safe_name(name, "Playlist"))?;
        let mut report = export(
            &tag_dir,
            tracks,
            playlists,
            Vec::new(),
            ExportLayout::Structured,
            progress,
        )?;
        if report.exported > 0 || report.tag_images > 0 {
            report.items = vec![(tag_dir, true)];
        } else {
            // `tag_dir` was created above for this export; remove any empty
            // playlist or partial subfolders if nothing local was exported.
            let _ = fs::remove_dir_all(&tag_dir);
            report.playlists = 0;
            report.items.clear();
        }
        return Ok(report);
    }

    let album_dirs = if layout == ExportLayout::Albums {
        album_folder_names(&tracks)
    } else {
        HashMap::new()
    };

    let mut current = ExportProgress {
        phase: ExportPhase::Tracks,
        processed: 0,
        total: tracks.len(),
    };
    progress(current);
    let mut report = ExportReport::default();
    let mut seen_items: HashSet<PathBuf> = HashSet::new();
    let mut record_item = |path: PathBuf, is_dir: bool, report: &mut ExportReport| {
        if seen_items.insert(path.clone()) {
            report.items.push((path, is_dir));
        }
    };
    let mut copied: HashMap<TrackId, (PathBuf, ExportTags, u32)> = HashMap::new();
    for track in tracks {
        let tags = track.tags;
        if let Some(audio) = track.audio {
            let artist = album_credit(&tags);
            let relative = match layout {
                ExportLayout::Structured => Path::new(&safe_name(artist, "Unknown Artist")).join(
                    safe_name(tags.album.as_deref().unwrap_or(""), "Unknown Album"),
                ),
                ExportLayout::Flat => PathBuf::new(),
                ExportLayout::Albums => {
                    let key = (artist.to_owned(), tags.album.clone().unwrap_or_default());
                    let dir_name = album_dirs
                        .get(&key)
                        .cloned()
                        .unwrap_or_else(|| safe_name(&key.1, "Unknown Album"));
                    PathBuf::from(dir_name)
                }
                ExportLayout::TagFolder => unreachable!(),
            };
            let dir = if relative.as_os_str().is_empty() {
                folder.to_path_buf()
            } else {
                folder.join(&relative)
            };
            let result = if relative.as_os_str().is_empty() {
                export_track(&audio, &dir, &file_stem(&tags), &tags)
            } else {
                create_export_dirs(folder, &relative)
                    .map_err(|error| failed(&dir, error))
                    .and_then(|()| export_track(&audio, &dir, &file_stem(&tags), &tags))
            };
            match result {
                Ok(path) => {
                    let name = path.file_name().map(PathBuf::from).unwrap_or_default();
                    let rel_file = if relative.as_os_str().is_empty() {
                        record_item(path.clone(), false, &mut report);
                        name
                    } else {
                        if let Some(first) = relative.components().next() {
                            record_item(folder.join(first), true, &mut report);
                        }
                        relative.join(name)
                    };
                    copied.insert(track.id, (rel_file, tags, track.duration_seconds));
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
    if layout == ExportLayout::Structured {
        for artist in &artists {
            let name = safe_name(&artist.name, "Unknown Artist");
            let slots = [
                (ArtistImageKind::Image, &artist.image),
                (ArtistImageKind::Banner, &artist.banner),
            ];
            for (kind, source) in slots {
                let Some(source) = source else { continue };
                match write_artist_image(folder, &name, kind, source) {
                    Ok(()) => {
                        report.artist_images += 1;
                        record_item(folder.join(&name), true, &mut report);
                    }
                    Err(error) => {
                        report
                            .failed
                            .push(format!("{} {}: {error}", artist.name, kind.stem()))
                    }
                }
            }
        }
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
        let stem = safe_name(&playlist.name, "Playlist");
        match write_playlist(folder, &stem, &playlist, &entries, &mut report) {
            Ok((playlist_path, artwork_path)) => {
                record_item(playlist_path, false, &mut report);
                if let Some(artwork_path) = artwork_path {
                    record_item(artwork_path, false, &mut report);
                }
            }
            Err(error) => {
                report
                    .failed
                    .push(format!("Playlist {}: {error}", playlist.name));
            }
        }
    }
    Ok(report)
}

/// Maps `(album_artist, album)` to its folder name for [`ExportLayout::Albums`],
/// prefixing the artist when two distinct artists share the same album name.
fn album_folder_names(tracks: &[ExportTrack]) -> HashMap<(String, String), String> {
    let mut by_album: HashMap<String, HashSet<String>> = HashMap::new();
    let mut keys: Vec<(String, String)> = Vec::new();
    for track in tracks {
        let artist = album_credit(&track.tags).to_owned();
        let album = track.tags.album.clone().unwrap_or_default();
        let folder = safe_name(&album, "Unknown Album");
        by_album.entry(folder).or_default().insert(artist.clone());
        keys.push((artist, album));
    }
    let mut names = HashMap::new();
    for (artist, album) in keys {
        let base = safe_name(&album, "Unknown Album");
        let collides = by_album.get(&base).is_some_and(|artists| artists.len() > 1);
        let name = if collides {
            safe_name(&format!("{artist} – {base}"), &base)
        } else {
            base
        };
        names.insert((artist, album), name);
    }
    names
}

/// Creates a brand-new real directory `parent/stem` (or `stem (2)`, `(3)`...).
fn create_unique_dir(parent: &Path, stem: &str) -> Result<PathBuf, ImportError> {
    for n in 1.. {
        let path = parent.join(numbered_stem(stem, n));
        match fs::create_dir(&path) {
            Ok(()) => return Ok(path),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(failed(&path, error)),
        }
    }
    unreachable!()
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

/// The name an album is filed under: its album artist, else the track's
/// first artist.
fn album_credit(tags: &ExportTags) -> &str {
    tags.album_artist
        .as_deref()
        .or_else(|| tags.artists.first().map(|artist| artist.name.as_str()))
        .unwrap_or("Unknown Artist")
}

fn label(track: &ExportTags) -> String {
    format!("{} – {}", track.artists, track.title)
}

fn one_line(text: &str) -> String {
    text.replace(char::is_control, " ")
}

/// A playlist and its artwork share the same numbered stem.
fn write_playlist(
    dir: &Path,
    stem: &str,
    playlist: &ExportPlaylist,
    entries: &str,
    report: &mut ExportReport,
) -> Result<(PathBuf, Option<PathBuf>), ImportError> {
    for n in 1.. {
        let stem = numbered_stem(stem, n);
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
        if artwork_written {
            report.tag_images += 1;
        }
        return Ok((path, artwork_written.then_some(artwork)));
    }
    unreachable!()
}

/// Copies the photo at `source` to `folder/artist/kind.ext`, as it is, never
/// over a file: the import looks for exactly that name.
fn write_artist_image(
    folder: &Path,
    artist: &str,
    kind: ArtistImageKind,
    source: &Path,
) -> Result<(), ImportError> {
    let (bytes, extension, _) =
        crate::prepare::read_artwork(source).map_err(|error| failed(source, error))?;
    let dir = folder.join(artist);
    create_export_dirs(folder, Path::new(artist)).map_err(|error| failed(&dir, error))?;
    let path = dir.join(format!("{}.{extension}", kind.stem()));
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)
        .map_err(|error| failed(&path, error))?;
    if let Err(error) = file.write_all(&bytes) {
        drop(file);
        let _ = fs::remove_file(&path);
        return Err(failed(&path, error));
    }
    Ok(())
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
}

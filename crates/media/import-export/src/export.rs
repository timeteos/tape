//! Exporting a track: a copy of its audio file, as stored, under a name of
//! the app's choosing, tagged with the library's fields of the track. The
//! stored file is only read, and no existing file is ever replaced.

use std::fs::{self, File, OpenOptions};
use std::io::{self, BufReader};
use std::path::{Path, PathBuf};

use lofty::config::WriteOptions;
use lofty::file::FileType;
use lofty::picture::{Picture, PictureType};
use lofty::prelude::{Accessor, TagExt};
use lofty::probe::Probe;
use lofty::tag::{ItemKey, Tag};
use tape_core::import::{ExportTags, ImportError};

/// Copies `audio` to `dir/stem.ext` (the extension told by its content),
/// or `dir/stem (2).ext`, `(3)`... when that name is taken, and writes
/// `tags` into the copy. Returns the copy's path.
pub fn export(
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
        FileType::Flac => "flac",
        FileType::Mpeg => "mp3",
        FileType::Mp4 => "m4a",
        FileType::Vorbis => "ogg",
        FileType::Opus => "opus",
        FileType::Wav => "wav",
        _ => return Err(unsupported()),
    };

    let (path, mut out) = create_new(dir, stem, extension)?;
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
        let name = match n {
            1 => format!("{stem}.{extension}"),
            n => format!("{stem} ({n}).{extension}"),
        };
        let path = dir.join(name);
        match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(file) => return Ok((path, file)),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(failed(&path, error)),
        }
    }
    unreachable!()
}

fn write_tags(path: &Path, file_type: FileType, fields: &ExportTags) -> Result<(), ImportError> {
    let mut tag = Tag::new(file_type.primary_tag_type());
    tag.set_title(fields.title.clone());
    tag.set_artist(fields.artist.clone());
    if let Some(sort) = &fields.artist_sort {
        tag.insert_text(ItemKey::TrackArtistSortOrder, sort.clone());
    }
    if let Some(sort) = &fields.album_artist_sort {
        tag.insert_text(ItemKey::AlbumArtistSortOrder, sort.clone());
    }
    if let Some(album) = &fields.album {
        tag.set_album(album.clone());
    }
    if let Some(album_artist) = &fields.album_artist {
        tag.insert_text(ItemKey::AlbumArtist, album_artist.clone());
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
    tag.save_to_path(path, WriteOptions::default())
        .map_err(|error| failed(path, error))
}

fn failed(path: &Path, error: impl std::fmt::Display) -> ImportError {
    ImportError::Failed(format!("{}: {error}", path.display()))
}

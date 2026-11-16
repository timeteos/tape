//! The fields of a track and its cover, read from the source's tags with
//! `lofty`. Read once, at import: the library holds them afterwards
//! (ADR 0006).

use std::path::Path;

use lofty::config::ParseOptions;
use lofty::picture::PictureType;
use lofty::prelude::{Accessor, AudioFile, TaggedFileExt};
use lofty::probe::Probe;
use lofty::tag::{ItemKey, Tag};

/// A track's fields, without its file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Fields {
    pub title: String,
    pub artist: String,
    pub album: Option<String>,
    pub album_artist: Option<String>,
    pub track_number: Option<u32>,
    pub disc_number: Option<u32>,
    pub year: Option<u32>,
    pub duration_seconds: Option<u32>,
    /// The front cover embedded in the file, or else its first picture.
    pub picture: Option<Vec<u8>>,
}

/// The fields of the file at `path`. A file whose tags cannot be read is
/// still imported, named after the file.
pub(crate) fn read(path: &Path) -> Fields {
    let tagged = Probe::open(path).ok().and_then(|probe| {
        probe
            .options(ParseOptions::new())
            .guess_file_type()
            .ok()?
            .read()
            .ok()
    });
    let Some(tagged) = tagged else {
        return fields(path, None, None, None);
    };
    let tag = tagged.primary_tag().or_else(|| tagged.first_tag());
    let duration = u32::try_from(tagged.properties().duration().as_secs()).ok();
    let pictures = tagged.tags().iter().flat_map(|tag| tag.pictures());
    let picture = pictures
        .clone()
        .find(|picture| picture.pic_type() == PictureType::CoverFront)
        .or_else(|| pictures.clone().next())
        .map(|picture| picture.data().to_vec())
        .filter(|data| !data.is_empty());
    fields(path, tag, duration, picture)
}

fn fields(
    path: &Path,
    tag: Option<&Tag>,
    duration_seconds: Option<u32>,
    picture: Option<Vec<u8>>,
) -> Fields {
    // Names are printable: control characters (ID3v2.4 separates the values
    // of a field with NUL) are dropped.
    let text = |value: Option<std::borrow::Cow<'_, str>>| {
        value
            .map(|value| value.trim().replace(char::is_control, ""))
            .filter(|value| !value.is_empty())
    };
    let album_artist =
        tag.and_then(|tag| text(tag.get_string(ItemKey::AlbumArtist).map(Into::into)));
    Fields {
        title: tag
            .and_then(|tag| text(tag.title()))
            .unwrap_or_else(|| file_title(path)),
        artist: tag
            .and_then(|tag| text(tag.artist()))
            .or_else(|| album_artist.clone())
            .unwrap_or_else(|| "Unknown Artist".to_owned()),
        album: tag.and_then(|tag| text(tag.album())),
        album_artist,
        track_number: tag.and_then(|tag| tag.track()),
        disc_number: tag.and_then(|tag| tag.disk()),
        year: tag.and_then(|tag| {
            tag.date().map(|date| u32::from(date.year)).or_else(|| {
                tag.get_string(ItemKey::Year)
                    .and_then(|year| year.trim().parse().ok())
            })
        }),
        duration_seconds,
        picture,
    }
}

fn file_title(path: &Path) -> String {
    path.file_stem()
        .and_then(|stem| stem.to_str())
        .map(|stem| stem.trim().to_owned())
        .filter(|stem| !stem.is_empty())
        .unwrap_or_else(|| "Unknown Title".to_owned())
}

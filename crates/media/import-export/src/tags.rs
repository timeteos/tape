//! The fields of a track and its cover, read from the source's tags with
//! `lofty`. Read once, at import: the library holds them afterwards
//! (ADR 0006).

use std::path::Path;
use std::time::Duration;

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
    pub artist_sort_name: Option<String>,
    pub album_artist_sort_name: Option<String>,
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
    let duration = whole_seconds(tagged.properties().duration());
    let pictures = tagged.tags().iter().flat_map(|tag| tag.pictures());
    let picture = pictures
        .clone()
        .find(|picture| picture.pic_type() == PictureType::CoverFront)
        .or_else(|| pictures.clone().next())
        .map(|picture| picture.data().to_vec())
        .filter(|data| !data.is_empty());
    fields(path, tag, duration, picture)
}

/// Read properties from the normalized copy if the source probe failed.
pub(crate) fn audio_duration(path: &Path) -> Option<u32> {
    let file = Probe::open(path)
        .ok()?
        .options(ParseOptions::new().read_tags(false))
        .guess_file_type()
        .ok()?
        .read()
        .ok()?;
    whole_seconds(file.properties().duration())
}

fn whole_seconds(duration: Duration) -> Option<u32> {
    if duration.is_zero() {
        return None;
    }
    u32::try_from(duration.as_secs().max(1)).ok()
}

fn fields(
    path: &Path,
    tag: Option<&Tag>,
    duration_seconds: Option<u32>,
    picture: Option<Vec<u8>>,
) -> Fields {
    // Names are printable: control characters (ID3v2.4 separates the values
    // of a field with NUL) are dropped, then the spaces around: a value of
    // only spaces and NULs is none. Truncate to the operation wire limit so a
    // single oversized tag never fails an import batch.
    let text = |value: Option<std::borrow::Cow<'_, str>>| {
        value
            .map(|value| truncate_text(&value.replace(char::is_control, "")))
            .filter(|value| !value.is_empty())
    };
    let album_artist =
        tag.and_then(|tag| text(tag.get_string(ItemKey::AlbumArtist).map(Into::into)));
    let artist = tag.and_then(|tag| text(tag.artist()));
    let album_artist_sort_name = tag.and_then(|tag| {
        text(
            tag.get_string(ItemKey::AlbumArtistSortOrder)
                .map(Into::into),
        )
    });
    let artist_sort_name = tag
        .and_then(|tag| {
            text(
                tag.get_string(ItemKey::TrackArtistSortOrder)
                    .map(Into::into),
            )
        })
        .or_else(|| {
            (artist.is_none() && album_artist.is_some())
                .then(|| album_artist_sort_name.clone())
                .flatten()
        });
    Fields {
        title: tag
            .and_then(|tag| text(tag.title()))
            .unwrap_or_else(|| file_title(path)),
        artist: artist
            .or_else(|| album_artist.clone())
            .unwrap_or_else(|| "Unknown Artist".to_owned()),
        album: tag.and_then(|tag| text(tag.album())),
        album_artist,
        artist_sort_name,
        album_artist_sort_name,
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

fn truncate_text(value: &str) -> String {
    let trimmed = value.trim();
    if trimmed.len() <= tape_core::ops::MAX_TEXT_BYTES {
        return trimmed.to_owned();
    }
    let mut end = tape_core::ops::MAX_TEXT_BYTES;
    while !trimmed.is_char_boundary(end) {
        end -= 1;
    }
    trimmed[..end].trim_end().to_owned()
}

fn file_title(path: &Path) -> String {
    path.file_stem()
        .and_then(|stem| stem.to_str())
        .map(truncate_text)
        .filter(|stem| !stem.is_empty())
        .unwrap_or_else(|| "Unknown Title".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn album_sort_follows_only_a_fallback_artist() {
        let mut tag = Tag::new(lofty::tag::TagType::Id3v2);
        tag.insert_text(ItemKey::AlbumArtist, "Ahmad Jamal".into());
        tag.insert_text(ItemKey::AlbumArtistSortOrder, "Jamal, Ahmad".into());
        let read = |tag: &Tag| fields(Path::new("song.mp3"), Some(tag), None, None);
        assert_eq!(read(&tag).artist_sort_name.as_deref(), Some("Jamal, Ahmad"));
        tag.set_artist("Guest".into());
        assert_eq!(read(&tag).artist_sort_name, None);
    }

    #[test]
    fn a_value_of_spaces_and_control_characters_is_none() {
        let mut tag = Tag::new(lofty::tag::TagType::Id3v2);
        tag.insert_text(ItemKey::AlbumArtist, "Ahmad Jamal".into());
        tag.insert_text(ItemKey::AlbumArtistSortOrder, " \0 \0".into());
        tag.set_artist(" Ahmad\0Jamal ".into());
        let read = fields(Path::new("song.mp3"), Some(&tag), None, None);
        assert_eq!(read.artist_sort_name, None);
        assert_eq!(read.artist, "AhmadJamal");
    }
}

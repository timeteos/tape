//! The fields of a track and its cover, read from the source's tags with
//! `lofty`. Read once, at import: the library holds them afterwards
//! (ADR 0006).

use std::path::Path;
use std::time::Duration;

use lofty::config::ParseOptions;
use lofty::file::{FileType, TaggedFile};
use lofty::id3::v2::{
    Frame, Id3v2Tag, SyncTextContentType, SynchronizedTextFrame, TimestampFormat,
};
use lofty::iff::wav::WavFile;
use lofty::mpeg::MpegFile;
use lofty::picture::PictureType;
use lofty::prelude::{Accessor, AudioFile, TaggedFileExt};
use lofty::probe::Probe;
use lofty::tag::{ItemKey, Tag};
use tape_core::Loudness;
use tape_core::lyrics::{LyricCue, LyricTimeUnit, TimedLyrics, valid_lyrics};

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
    pub lyrics: Option<String>,
    pub timed_lyrics: Option<TimedLyrics>,
    pub duration_seconds: Option<u32>,
    /// The loudness the file's own gain tags say (ADR 0007).
    pub loudness: Option<Loudness>,
    /// The front cover embedded in the file, or else its first picture.
    pub picture: Option<Vec<u8>>,
}

/// The fields of the file at `path`. A file whose tags cannot be read is
/// still imported, named after the file.
pub(crate) fn read(path: &Path) -> Fields {
    let Some((tagged, id3_lyrics)) = read_tags(path) else {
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
    let mut fields = fields(path, tag, duration, picture);
    if let Some((lyrics, timed_lyrics)) = id3_lyrics {
        fields.lyrics = lyrics;
        fields.timed_lyrics = timed_lyrics;
    } else {
        fields.lyrics = tag.and_then(|tag| {
            [ItemKey::Lyrics, ItemKey::UnsyncLyrics]
                .into_iter()
                .flat_map(|key| tag.get_strings(key))
                .find(|text| valid_lyrics(text))
                .map(str::to_owned)
        });
    }
    fields
}

type Id3Lyrics = (Option<String>, Option<TimedLyrics>);

fn read_tags(path: &Path) -> Option<(TaggedFile, Option<Id3Lyrics>)> {
    let options = ParseOptions::new();
    let probe = Probe::open(path)
        .ok()?
        .options(options)
        .guess_file_type()
        .ok()?;
    match probe.file_type()? {
        FileType::Mpeg => {
            let file = MpegFile::read_from(&mut probe.into_inner(), options).ok()?;
            let lyrics = file.id3v2().map(|tag| read_id3_lyrics(tag, FileType::Mpeg));
            Some((file.into(), lyrics))
        }
        FileType::Wav => {
            let file = WavFile::read_from(&mut probe.into_inner(), options).ok()?;
            let lyrics = file.id3v2().map(|tag| read_id3_lyrics(tag, FileType::Wav));
            Some((file.into(), lyrics))
        }
        _ => Some((probe.read().ok()?, None)),
    }
}

fn read_id3_lyrics(tag: &Id3v2Tag, file_type: FileType) -> Id3Lyrics {
    // Converting an ID3 tag to a generic tag splits USLT text at embedded NULs.
    let lyrics = tag.into_iter().find_map(|frame| match frame {
        Frame::UnsynchronizedText(frame) if valid_lyrics(&frame.content) => {
            Some(frame.content.to_string())
        }
        _ => None,
    });
    let timed_lyrics = tag
        .into_iter()
        .find_map(|frame| read_timed_lyrics(frame, file_type));
    (lyrics, timed_lyrics)
}

fn read_timed_lyrics(frame: &Frame<'_>, file_type: FileType) -> Option<TimedLyrics> {
    let Frame::Binary(frame) = frame else {
        return None;
    };
    if frame.id().as_str() != "SYLT" {
        return None;
    }
    let frame = SynchronizedTextFrame::parse(&frame.data, frame.flags()).ok()?;
    if frame.content_type != SyncTextContentType::Lyrics {
        return None;
    }
    let unit = match frame.timestamp_format {
        TimestampFormat::MS => LyricTimeUnit::Milliseconds,
        TimestampFormat::MPEG if file_type == FileType::Mpeg => LyricTimeUnit::MpegFrames,
        TimestampFormat::MPEG => return None,
    };
    let lyrics = TimedLyrics {
        unit,
        cues: frame
            .content
            .into_iter()
            .map(|(timestamp, text)| LyricCue { timestamp, text })
            .collect(),
    };
    lyrics.is_valid().then_some(lyrics)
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
        lyrics: None,
        timed_lyrics: None,
        loudness: tag.and_then(tag_loudness),
        picture,
    }
}

/// ReplayGain 2.0 sets a track to -18 LUFS, so its track gain says the
/// loudness is `-18 - gain`. Album gains are not read, and a loudness that is
/// not plausible ([`Loudness::from_lufs`]) is none.
fn tag_loudness(tag: &Tag) -> Option<Loudness> {
    let gain = tag
        .get_string(ItemKey::ReplayGainTrackGain)
        // NUL ends ID3v2.4 values.
        .map(|value| value.replace(char::is_control, ""))
        .and_then(|value| parse_replay_gain(&value))?;
    Loudness::from_lufs(-18.0 - gain)
}

/// "-6.52 dB", with or without the unit, spaces and case.
fn parse_replay_gain(value: &str) -> Option<f64> {
    let value = value.trim();
    let number = match value.len().checked_sub(2).and_then(|at| value.get(at..)) {
        Some(unit) if unit.eq_ignore_ascii_case("db") => &value[..value.len() - 2],
        _ => value,
    };
    number
        .trim()
        .parse::<f64>()
        .ok()
        .filter(|gain| gain.is_finite())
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
    fn loudness_comes_from_the_track_gain_tags() {
        let loudness = |key: ItemKey, value: &str| {
            let mut tag = Tag::new(lofty::tag::TagType::VorbisComments);
            tag.insert_text(key, value.into());
            tag_loudness(&tag).map(Loudness::lufs)
        };
        let replay = |value: &str| loudness(ItemKey::ReplayGainTrackGain, value);
        let near = |found: Option<f64>, expected: f64| {
            assert!((found.unwrap() - expected).abs() < 0.01, "{found:?}")
        };
        near(replay("-6.52 dB"), -11.48);
        near(replay(" +2.5db "), -20.5);
        near(replay("-3"), -15.0);
        assert_eq!(replay("loud"), None);
        assert_eq!(replay(""), None);
        assert_eq!(replay("inf dB"), None);
        // Not a plausible loudness: none, not a clamped value.
        assert_eq!(replay("-200 dB"), None);
        assert_eq!(replay("+80 dB"), None);
        // Control characters (NUL ends ID3v2.4 values) are dropped.
        near(replay("-6.52\0 dB\0"), -11.48);
        // The album gain is not the track's.
        assert_eq!(loudness(ItemKey::ReplayGainAlbumGain, "-6 dB"), None);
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

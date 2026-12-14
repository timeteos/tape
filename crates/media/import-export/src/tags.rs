//! The fields of a track and its cover, read from the source's tags with
//! `lofty`. Read once, at import: the library holds them afterwards
//! (ADR 0006).

use std::path::Path;
use std::time::Duration;

use lofty::config::ParseOptions;
use lofty::file::{FileType, TaggedFile};
use lofty::flac::FlacFile;
use lofty::id3::v2::{
    Frame, Id3v2Tag, SyncTextContentType, SynchronizedTextFrame, TimestampFormat,
};
use lofty::iff::wav::WavFile;
use lofty::mp4::{Atom, AtomData, AtomIdent, Mp4File};
use lofty::mpeg::MpegFile;
use lofty::picture::PictureType;
use lofty::prelude::{Accessor, AudioFile, TaggedFileExt};
use lofty::probe::Probe;
use lofty::tag::{ItemKey, Tag};
use tape_core::lyrics::{LyricCue, LyricTimeUnit, TimedLyrics, valid_lyrics};
use tape_core::ops::MAX_TRACK_ARTISTS;
use tape_core::{Loudness, TrackArtist, TrackArtists};

/// A track's fields, without its file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Fields {
    pub title: String,
    pub artists: TrackArtists,
    pub album: Option<String>,
    pub album_artist: Option<String>,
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
    let Some((tagged, extras)) = read_tags(path) else {
        return fields(path, None, &[], None, None);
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
    let mut fields = fields(path, tag, &extras.artists_sort, duration, picture);
    if let Some((lyrics, timed_lyrics)) = extras.lyrics {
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

/// What the file says that the generic tag does not: its ID3 lyrics and the
/// values of `ARTISTSSORT`, which lofty has no key for (read from the
/// format's own tag: Vorbis comment, `TXXX` frame, iTunes freeform atom).
struct Extras {
    lyrics: Option<Id3Lyrics>,
    artists_sort: Vec<String>,
}

fn read_tags(path: &Path) -> Option<(TaggedFile, Extras)> {
    let options = ParseOptions::new();
    let probe = Probe::open(path)
        .ok()?
        .options(options)
        .guess_file_type()
        .ok()?;
    let id3 = |tag: &Id3v2Tag, file_type| Extras {
        lyrics: Some(read_id3_lyrics(tag, file_type)),
        artists_sort: id3_artists_sort(tag),
    };
    let none = Extras {
        lyrics: None,
        artists_sort: Vec::new(),
    };
    match probe.file_type()? {
        FileType::Mpeg => {
            let file = MpegFile::read_from(&mut probe.into_inner(), options).ok()?;
            let extras = file.id3v2().map_or(none, |tag| id3(tag, FileType::Mpeg));
            Some((file.into(), extras))
        }
        FileType::Wav => {
            let file = WavFile::read_from(&mut probe.into_inner(), options).ok()?;
            let extras = file.id3v2().map_or(none, |tag| id3(tag, FileType::Wav));
            Some((file.into(), extras))
        }
        FileType::Flac => {
            let file = FlacFile::read_from(&mut probe.into_inner(), options).ok()?;
            let artists_sort = file.vorbis_comments().map_or_else(Vec::new, |tag| {
                tag.get_all(ARTISTS_SORT).map(str::to_owned).collect()
            });
            Some((
                file.into(),
                Extras {
                    artists_sort,
                    ..none
                },
            ))
        }
        FileType::Mp4 => {
            let file = Mp4File::read_from(&mut probe.into_inner(), options).ok()?;
            let artists_sort = file.ilst().map_or_else(Vec::new, |tag| {
                tag.get(&mp4_artists_sort())
                    .into_iter()
                    .flat_map(Atom::data)
                    .filter_map(|data| match data {
                        AtomData::UTF8(text) => Some(text.clone()),
                        _ => None,
                    })
                    .collect()
            });
            Some((
                file.into(),
                Extras {
                    artists_sort,
                    ..none
                },
            ))
        }
        _ => Some((probe.read().ok()?, none)),
    }
}

/// The tag's name for the sort names of the artists, one value per artist.
pub(crate) const ARTISTS_SORT: &str = "ARTISTSSORT";

pub(crate) fn mp4_artists_sort() -> AtomIdent<'static> {
    AtomIdent::Freeform {
        mean: "com.apple.iTunes".into(),
        name: ARTISTS_SORT.into(),
    }
}

/// An ID3v2 frame holds the values of a field in one text, NUL-separated.
fn id3_artists_sort(tag: &Id3v2Tag) -> Vec<String> {
    tag.into_iter()
        .find_map(|frame| match frame {
            Frame::UserText(frame) if frame.description == ARTISTS_SORT => {
                Some(frame.content.split('\0').map(str::to_owned).collect())
            }
            _ => None,
        })
        .unwrap_or_default()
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

/// A name or sort name is printable: control characters (ID3v2.4 separates
/// the values of a field with NUL) are dropped, then the spaces around: a
/// value of only spaces and NULs is none. Truncated to the operation wire
/// limit so a single oversized tag never fails an import batch.
fn clean(value: &str) -> Option<String> {
    Some(truncate_text(&value.replace(char::is_control, ""))).filter(|value| !value.is_empty())
}

/// The artists the tag lists (ADR 0017): the values of `ARTISTS`, with the
/// sort names of `ARTISTSSORT` at the same positions; else the values of
/// `ARTIST`, or its one text split at "feat."; as many as fit the limits of
/// [`TrackArtists`] (eight, and their total size), in order. With one artist,
/// `ARTISTSORT` is its sort name.
fn read_artists(path: &Path, tag: &Tag, artists_sort: &[String]) -> TrackArtists {
    let values = |key: ItemKey| tag.get_strings(key).map(clean).collect::<Vec<_>>();
    let mut names = values(ItemKey::TrackArtists);
    let mut sorts: Vec<Option<String>> = artists_sort.iter().map(|sort| clean(sort)).collect();
    if names.iter().all(Option::is_none) {
        names = values(ItemKey::TrackArtist);
        if let [Some(only)] = names.as_slice() {
            names = split_featuring(only).into_iter().map(Some).collect();
        }
        sorts = Vec::new();
    }
    let mut artists = TrackArtists::default();
    let mut dropped = Vec::new();
    // Sort names pair with names by position; a blank name goes with its own.
    for (index, name) in names.into_iter().enumerate() {
        let Some(name) = name else { continue };
        if artists.contains(&name) {
            continue;
        }
        let sort_name = sorts.get(index).cloned().flatten();
        let mut next = artists.as_slice().to_vec();
        next.push(TrackArtist {
            name: name.clone(),
            sort_name,
        });
        match TrackArtists::new(next) {
            Ok(list) => artists = list,
            Err(_) => dropped.push(name),
        }
    }
    if !dropped.is_empty() {
        log::warn!(
            "{}: more than {MAX_TRACK_ARTISTS} artists or too long, dropped {}",
            path.display(),
            dropped.join(", ")
        );
    }
    if let [only] = artists.as_slice()
        && only.sort_name.is_none()
        && let Some(sort) = tag
            .get_string(ItemKey::TrackArtistSortOrder)
            .and_then(clean)
    {
        let name = only.name.clone();
        artists.set_sort_name(&name, Some(sort));
    }
    artists
}

/// `artist` cut at each " feat. ", " ft. " and " featuring " (any case).
fn split_featuring(artist: &str) -> Vec<String> {
    const SEPARATORS: [&str; 3] = [" feat. ", " ft. ", " featuring "];
    let lower = artist.to_ascii_lowercase();
    let mut parts = Vec::new();
    let (mut start, mut at) = (0, 0);
    while at < lower.len() {
        match SEPARATORS
            .iter()
            .find(|separator| lower.as_bytes()[at..].starts_with(separator.as_bytes()))
        {
            Some(separator) => {
                parts.push(&artist[start..at]);
                at += separator.len();
                start = at;
            }
            None => at += 1,
        }
    }
    parts.push(&artist[start..]);
    parts.into_iter().filter_map(clean).collect()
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
    artists_sort: &[String],
    duration_seconds: Option<u32>,
    picture: Option<Vec<u8>>,
) -> Fields {
    let text = |value: Option<std::borrow::Cow<'_, str>>| value.and_then(|value| clean(&value));
    let album_artist =
        tag.and_then(|tag| text(tag.get_string(ItemKey::AlbumArtist).map(Into::into)));
    let album_artist_sort_name = tag.and_then(|tag| {
        text(
            tag.get_string(ItemKey::AlbumArtistSortOrder)
                .map(Into::into),
        )
    });
    let mut artists = tag.map_or_else(TrackArtists::default, |tag| {
        read_artists(path, tag, artists_sort)
    });
    if artists.is_empty()
        && let Some(name) = &album_artist
    {
        // Only an album artist: it is the track's artist too.
        artists = TrackArtists::one(name);
        artists.set_sort_name(name, album_artist_sort_name.clone());
    }
    Fields {
        title: tag
            .and_then(|tag| text(tag.title()))
            .unwrap_or_else(|| file_title(path)),
        artists,
        album: tag.and_then(|tag| text(tag.album())),
        album_artist,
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

/// The loudness the ReplayGain track gain says. Album gains are not read,
/// and a loudness that is not plausible ([`Loudness::from_lufs`]) is none.
fn tag_loudness(tag: &Tag) -> Option<Loudness> {
    let gain = tag
        .get_string(ItemKey::ReplayGainTrackGain)
        // NUL ends ID3v2.4 values.
        .map(|value| value.replace(char::is_control, ""))
        .and_then(|value| parse_replay_gain(&value))?;
    Loudness::from_replay_gain(gain)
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
        let read = |tag: &Tag| fields(Path::new("song.mp3"), Some(tag), &[], None, None);
        let sort = |tag: &Tag| read(tag).artists.first().unwrap().sort_name.clone();
        assert_eq!(sort(&tag).as_deref(), Some("Jamal, Ahmad"));
        tag.set_artist("Guest".into());
        assert_eq!(sort(&tag), None);
    }

    #[test]
    fn artists_come_from_the_tag_in_order() {
        let read = |tag: &Tag, sorts: &[&str]| {
            let sorts: Vec<String> = sorts.iter().map(|sort| sort.to_string()).collect();
            let artists = fields(Path::new("song.mp3"), Some(tag), &sorts, None, None).artists;
            artists
                .iter()
                .map(|artist| (artist.name.clone(), artist.sort_name.clone()))
                .collect::<Vec<_>>()
        };
        let named = |name: &str, sort: Option<&str>| (name.to_owned(), sort.map(str::to_owned));
        let mut tag = Tag::new(lofty::tag::TagType::VorbisComments);
        assert!(read(&tag, &[]).is_empty());
        tag.set_artist("Disiz FEAT. Theodora ft. Aya  featuring Disiz".into());
        assert_eq!(
            read(&tag, &["ignored"]),
            [
                named("Disiz", None),
                named("Theodora", None),
                named("Aya", None)
            ]
        );
        tag.set_artist("Simon & Garfunkel".into());
        tag.insert_text(ItemKey::TrackArtistSortOrder, "Garfunkel".into());
        assert_eq!(
            read(&tag, &[]),
            [named("Simon & Garfunkel", Some("Garfunkel"))]
        );
        tag.push(lofty::tag::TagItem::new(
            ItemKey::TrackArtists,
            lofty::tag::ItemValue::Text("Burial".into()),
        ));
        tag.push(lofty::tag::TagItem::new(
            ItemKey::TrackArtists,
            lofty::tag::ItemValue::Text("Four Tet".into()),
        ));
        assert_eq!(
            read(&tag, &["", "Tet, Four"]),
            [named("Burial", None), named("Four Tet", Some("Tet, Four"))]
        );
    }

    #[test]
    fn more_than_eight_artists_keep_the_first_eight() {
        let mut tag = Tag::new(lofty::tag::TagType::VorbisComments);
        for n in 1..=9 {
            tag.push(lofty::tag::TagItem::new(
                ItemKey::TrackArtists,
                lofty::tag::ItemValue::Text(format!("Artist {n}")),
            ));
        }
        let artists = fields(Path::new("song.flac"), Some(&tag), &[], None, None).artists;
        assert_eq!(artists.len(), 8);
        assert!(!artists.contains("Artist 9"));
    }

    #[test]
    fn blank_artist_names_drop_with_their_own_sort_names() {
        let mut tag = Tag::new(lofty::tag::TagType::VorbisComments);
        for name in ["A", " ", "B"] {
            tag.push(lofty::tag::TagItem::new(
                ItemKey::TrackArtists,
                lofty::tag::ItemValue::Text(name.into()),
            ));
        }
        let sorts = ["a".to_owned(), "blank".to_owned(), "b".to_owned()];
        let artists = fields(Path::new("song.flac"), Some(&tag), &sorts, None, None).artists;
        let read: Vec<_> = artists
            .iter()
            .map(|artist| (artist.name.as_str(), artist.sort_name.as_deref()))
            .collect();
        assert_eq!(read, [("A", Some("a")), ("B", Some("b"))]);
    }

    #[test]
    fn artists_past_the_total_size_are_dropped_not_a_panic() {
        let mut tag = Tag::new(lofty::tag::TagType::VorbisComments);
        for n in 0..3 {
            tag.push(lofty::tag::TagItem::new(
                ItemKey::TrackArtists,
                lofty::tag::ItemValue::Text(format!("{n}{}", "x".repeat(1_499))),
            ));
        }
        let artists = fields(Path::new("song.flac"), Some(&tag), &[], None, None).artists;
        assert_eq!(artists.len(), 2);
        assert!(artists.validate().is_ok());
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
        let read = fields(Path::new("song.mp3"), Some(&tag), &[], None, None);
        assert_eq!(read.album_artist_sort_name, None);
        assert_eq!(read.artists, TrackArtists::one("AhmadJamal"));
    }
}

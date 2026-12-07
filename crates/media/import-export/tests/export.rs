//! `export` on the normalized copies of real files.

use std::fs;
use std::path::{Path, PathBuf};

use lofty::picture::PictureType;
use lofty::prelude::{Accessor, TagExt, TaggedFileExt};
use lofty::tag::ItemKey;
use tape_core::TrackId;
use tape_core::import::{ExportPlaylist, ExportTags, ExportTrack, Source};
use tape_import_export::{export, prepare};

const PNG: &[u8] = &[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, 9, 9];

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

/// The stored copy of a fixture: extensionless and without tags, as the
/// library keeps it.
fn stored(name: &str, scratch: &Path) -> PathBuf {
    let path = fixture(name);
    let metadata = fs::metadata(&path).unwrap();
    let source = Source {
        path,
        size: metadata.len(),
        modified: metadata.modified().unwrap(),
        folder_cover: None,
    };
    prepare(&source, scratch).unwrap().audio.path
}

fn tags(cover: Option<PathBuf>) -> ExportTags {
    ExportTags {
        title: "Edited Title".into(),
        artist: "Edited Artist".into(),
        album: Some("Edited Album".into()),
        album_artist: Some("Various".into()),
        artist_sort_name: Some("Artist, Edited".into()),
        album_artist_sort_name: Some("Artist, Edited".into()),
        track_number: Some(7),
        disc_number: Some(2),
        year: Some(1999),
        lyrics: None,
        timed_lyrics: None,
        cover,
    }
}

#[test]
fn export_copies_each_format_with_the_library_fields_and_cover() {
    let dir = tempfile::tempdir().unwrap();
    let cover = dir.path().join("cover");
    fs::write(&cover, PNG).unwrap();
    for (fixture, extension) in [
        ("sine.flac", "flac"),
        ("sine.mp3", "mp3"),
        ("sine.m4a", "m4a"),
        ("sine.wav", "wav"),
    ] {
        let audio = stored(fixture, dir.path());
        let before = fs::read(&audio).unwrap();

        let report = export(
            dir.path(),
            vec![track(Some(audio.clone()), tags(Some(cover.clone())))],
            vec![],
            &|_| {},
        )
        .unwrap_or_else(|error| panic!("{fixture}: {error}"));
        assert_eq!(report.exported, 1, "{:?}", report.failed);
        let path = dir.path().join(format!(
            "Various/Edited Album/2-07 Edited Title.{extension}"
        ));
        assert_eq!(
            fs::read(&audio).unwrap(),
            before,
            "{fixture}: stored file changed"
        );
        let file = lofty::read_from_path(&path).unwrap();
        let tag = file.primary_tag().unwrap();
        assert_eq!(tag.title().as_deref(), Some("Edited Title"), "{fixture}");
        assert_eq!(tag.artist().as_deref(), Some("Edited Artist"), "{fixture}");
        assert_eq!(tag.album().as_deref(), Some("Edited Album"), "{fixture}");
        assert_eq!(
            tag.get_string(ItemKey::AlbumArtist),
            Some("Various"),
            "{fixture}"
        );
        assert_eq!(
            tag.get_string(ItemKey::TrackArtistSortOrder),
            Some("Artist, Edited"),
            "{fixture}"
        );
        assert_eq!(
            tag.get_string(ItemKey::AlbumArtistSortOrder),
            Some("Artist, Edited"),
            "{fixture}"
        );
        assert_eq!(tag.track(), Some(7), "{fixture}");
        assert_eq!(tag.disk(), Some(2), "{fixture}");
        assert_eq!(tag.date().map(|date| date.year), Some(1999), "{fixture}");
        assert_eq!(tag.pictures().len(), 1, "{fixture}");
        // MP4 covers have no picture type.
        if extension != "m4a" {
            assert_eq!(tag.pictures()[0].pic_type(), PictureType::CoverFront);
        }
        assert_eq!(tag.pictures()[0].data(), PNG, "{fixture}");
        let metadata = fs::metadata(&path).unwrap();
        let imported = prepare(
            &Source {
                path: path.clone(),
                size: metadata.len(),
                modified: metadata.modified().unwrap(),
                folder_cover: None,
            },
            dir.path(),
        )
        .unwrap();
        assert_eq!(
            imported.track.artist_sort_name.as_deref(),
            Some("Artist, Edited")
        );
        assert_eq!(
            imported.track.album_artist_sort_name.as_deref(),
            Some("Artist, Edited")
        );
        fs::remove_file(path).unwrap();
    }
}

fn track(audio: Option<PathBuf>, tags: ExportTags) -> ExportTrack {
    ExportTrack {
        id: TrackId("0000000000000001-1".into()),
        audio,
        tags,
        duration_seconds: 1,
    }
}

#[test]
fn export_layout_playlists_missing_audio_and_existing_files() {
    let dir = tempfile::tempdir().unwrap();
    let audio = stored("sine.flac", dir.path());
    let mut fields = tags(None);
    fields.artist = "#AC/DC".into();
    fields.album_artist = None;
    fields.album = None;
    let album = dir.path().join("#AC_DC/Unknown Album");
    fs::create_dir_all(&album).unwrap();
    let taken = album.join("2-07 Edited Title.flac");
    fs::write(&taken, b"the user's own file").unwrap();
    let item = track(Some(audio), fields.clone());
    let playlist = ExportPlaylist {
        image: None,
        description: None,
        name: "Road: trip".into(),
        tracks: vec![item.id.clone()],
    };
    let empty = ExportPlaylist {
        image: None,
        description: None,
        name: "Empty".into(),
        tracks: vec![],
    };
    let mut missing = track(None, fields);
    missing.id = TrackId("0000000000000001-2".into());
    let report = export(
        dir.path(),
        vec![item.clone(), missing],
        vec![playlist, empty],
        &|_| {},
    )
    .unwrap();
    assert_eq!(
        (report.exported, report.playlists, report.missing.len()),
        (1, 2, 1)
    );
    assert!(report.failed.is_empty());
    assert_eq!(fs::read(&taken).unwrap(), b"the user's own file");
    assert!(album.join("2-07 Edited Title (2).flac").is_file());
    let text = fs::read_to_string(dir.path().join("Road_ trip.m3u8")).unwrap();
    assert!(text.contains("./#AC_DC/Unknown Album/2-07 Edited Title (2).flac\n"));
    assert_eq!(
        fs::read_to_string(dir.path().join("Empty.m3u8")).unwrap(),
        "#EXTM3U\n#PLAYLIST:Empty\n"
    );
    let report = export(dir.path(), vec![item], vec![], &|_| {}).unwrap();
    assert_eq!(report.exported, 1);
    assert!(album.join("2-07 Edited Title (3).flac").is_file());
}

#[test]
fn embedded_lyrics_round_trip_through_normal_import_and_export() {
    use lofty::TextEncoding;
    use lofty::config::WriteOptions;
    use lofty::id3::v2::{
        BinaryFrame, Frame, Id3v2Tag, SyncTextContentType, SynchronizedTextFrame, TimestampFormat,
        UnsynchronizedTextFrame,
    };
    use lofty::tag::{Tag, TagType};
    use tape_core::lyrics::{LyricCue, LyricTimeUnit, TimedLyrics};

    let lyrics = "  [00:01.00]First verse é\r\n\r\n第二行\nFinal line\n";
    for (name, extension, native_key, time_unit, plain_key, keeps_timing) in [
        (
            "sine.mp3",
            "mp3",
            b"USLT".as_slice(),
            Some(LyricTimeUnit::Milliseconds),
            Some(ItemKey::UnsyncLyrics),
            true,
        ),
        (
            "sine.mp3",
            "mp3",
            b"USLT".as_slice(),
            Some(LyricTimeUnit::MpegFrames),
            None,
            true,
        ),
        (
            "sine.mp3",
            "mp3",
            b"USLT".as_slice(),
            None,
            Some(ItemKey::UnsyncLyrics),
            false,
        ),
        (
            "sine.wav",
            "wav",
            b"USLT".as_slice(),
            Some(LyricTimeUnit::Milliseconds),
            Some(ItemKey::UnsyncLyrics),
            true,
        ),
        (
            "sine.wav",
            "wav",
            b"USLT".as_slice(),
            Some(LyricTimeUnit::MpegFrames),
            Some(ItemKey::UnsyncLyrics),
            false,
        ),
        (
            "sine.wav",
            "wav",
            b"USLT".as_slice(),
            None,
            Some(ItemKey::UnsyncLyrics),
            false,
        ),
        (
            "sine.flac",
            "flac",
            b"LYRICS=".as_slice(),
            Some(LyricTimeUnit::Milliseconds),
            Some(ItemKey::UnsyncLyrics),
            false,
        ),
        (
            "sine.m4a",
            "m4a",
            b"\xa9lyr".as_slice(),
            Some(LyricTimeUnit::Milliseconds),
            Some(ItemKey::Lyrics),
            false,
        ),
        (
            "sine-alac.m4a",
            "m4a",
            b"\xa9lyr".as_slice(),
            None,
            Some(ItemKey::Lyrics),
            false,
        ),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join(name);
        fs::copy(fixture(name), &source).unwrap();
        let plain_lyrics = plain_key.map(|_| lyrics);
        let timed_lyrics = time_unit.map(|unit| TimedLyrics {
            unit,
            cues: vec![
                LyricCue {
                    timestamp: 0,
                    text: "First é".into(),
                },
                LyricCue {
                    timestamp: 21,
                    text: "\n第二行".into(),
                },
            ],
        });
        if matches!(extension, "mp3" | "wav") {
            // Match ID3v2.3 files with UTF-16 and an explicit language.
            let options = WriteOptions::default().use_id3v23(true);
            let mut tag = Id3v2Tag::default();
            if let Some(text) = plain_lyrics {
                tag.insert(Frame::UnsynchronizedText(UnsynchronizedTextFrame::new(
                    TextEncoding::UTF16,
                    *b"eng",
                    "Verse",
                    text,
                )));
            }
            if let Some(timed) = &timed_lyrics {
                let frame = SynchronizedTextFrame::new(
                    TextEncoding::UTF16,
                    *b"eng",
                    match timed.unit {
                        LyricTimeUnit::Milliseconds => TimestampFormat::MS,
                        LyricTimeUnit::MpegFrames => TimestampFormat::MPEG,
                    },
                    SyncTextContentType::Lyrics,
                    Some("Verse".into()),
                    timed
                        .cues
                        .iter()
                        .map(|cue| (cue.timestamp, cue.text.clone()))
                        .collect(),
                );
                tag.insert(Frame::Binary(BinaryFrame::new(
                    frame.id().into_owned(),
                    frame.as_bytes(options).unwrap(),
                )));
            }
            tag.save_to_path(&source, options).unwrap();
        } else {
            let tag_type = if extension == "flac" {
                TagType::VorbisComments
            } else {
                TagType::Mp4Ilst
            };
            let mut tag = Tag::new(tag_type);
            assert!(tag.insert_text(plain_key.unwrap(), lyrics.into()));
            tag.save_to_path(&source, WriteOptions::default()).unwrap();
        }
        let expected_timing = timed_lyrics.as_ref().filter(|_| keeps_timing);
        let source_bytes = fs::read(&source).unwrap();
        let prepare_path = |path: &Path| {
            let metadata = fs::metadata(path).unwrap();
            prepare(
                &Source {
                    path: path.into(),
                    size: metadata.len(),
                    modified: metadata.modified().unwrap(),
                    folder_cover: None,
                },
                dir.path(),
            )
            .unwrap()
        };
        let imported = prepare_path(&source);
        assert_eq!(imported.track.lyrics.as_deref(), plain_lyrics, "{name}");
        assert_eq!(
            imported.track.timed_lyrics.as_ref(),
            expected_timing,
            "{name}"
        );
        let mut export_tags = tags(None);
        export_tags.lyrics = imported.track.lyrics;
        export_tags.timed_lyrics = timed_lyrics.clone();
        let audio_bytes = fs::read(&imported.audio.path).unwrap();
        let report = export(
            dir.path(),
            vec![ExportTrack {
                id: TrackId("lyrics".into()),
                audio: Some(imported.audio.path.clone()),
                duration_seconds: imported.track.duration_seconds,
                tags: export_tags,
            }],
            vec![],
            &|_| {},
        )
        .unwrap();
        assert_eq!(report.exported, 1, "{:?}", report.failed);
        let output = dir.path().join(format!(
            "Various/Edited Album/2-07 Edited Title.{extension}"
        ));
        let output_bytes = fs::read(&output).unwrap();
        assert_eq!(
            output_bytes
                .windows(native_key.len())
                .any(|key| key == native_key),
            plain_lyrics.is_some()
        );
        assert_eq!(
            output_bytes.windows(4).any(|key| key == b"SYLT"),
            keeps_timing
        );
        let reimported = prepare_path(&output);
        assert_eq!(reimported.track.lyrics.as_deref(), plain_lyrics, "{name}");
        assert_eq!(
            reimported.track.timed_lyrics.as_ref(),
            expected_timing,
            "{name}"
        );
        assert_eq!(reimported.audio.blob, imported.audio.blob, "{name}");
        assert_eq!(fs::read(&imported.audio.path).unwrap(), audio_bytes);
        assert_eq!(fs::read(&source).unwrap(), source_bytes);
    }
}

#[test]
fn import_skips_unusable_id3_lyrics_and_keeps_other_metadata() {
    use lofty::TextEncoding;
    use lofty::config::WriteOptions;
    use lofty::id3::v2::{
        BinaryFrame, Frame, FrameId, Id3v2Tag, SyncTextContentType, SynchronizedTextFrame,
        TimestampFormat, UnsynchronizedTextFrame,
    };
    use tape_core::lyrics::MAX_LYRICS_BYTES;

    let options = WriteOptions::default();
    let dir = tempfile::tempdir().unwrap();
    let oversized_fragment = format!("{}\0tail", "x".repeat(MAX_LYRICS_BYTES + 1));
    let oversized_text = "é".repeat(MAX_LYRICS_BYTES / 2 + 1);
    for name in ["sine.mp3", "sine.wav"] {
        let source = dir.path().join(name);
        fs::copy(fixture(name), &source).unwrap();
        let mut tag = Id3v2Tag::default();
        tag.set_title("Title to keep".into());
        for (description, text) in [
            ("empty", ""),
            ("nul", "verse\0refrain"),
            ("oversized", &oversized_text),
            ("oversized with NUL", &oversized_fragment),
        ] {
            tag.insert(Frame::UnsynchronizedText(UnsynchronizedTextFrame::new(
                TextEncoding::UTF8,
                *b"eng",
                description,
                text.to_owned(),
            )));
        }
        let timed = SynchronizedTextFrame::new(
            TextEncoding::UTF8,
            *b"eng",
            TimestampFormat::MS,
            SyncTextContentType::TextTranscription,
            None,
            vec![(42, "Spoken text".into())],
        );
        for (expected, timed_frame) in [
            (None, vec![0xff]),
            (
                Some("Usable verse\nRefrain"),
                timed.as_bytes(options).unwrap(),
            ),
        ] {
            tag.insert(Frame::Binary(BinaryFrame::new(
                FrameId::new("SYLT").unwrap(),
                timed_frame,
            )));
            if let Some(text) = expected {
                tag.insert(Frame::UnsynchronizedText(UnsynchronizedTextFrame::new(
                    TextEncoding::UTF8,
                    *b"eng",
                    "usable",
                    text,
                )));
            }
            tag.save_to_path(&source, options).unwrap();
            let metadata = fs::metadata(&source).unwrap();
            let imported = prepare(
                &Source {
                    path: source.clone(),
                    size: metadata.len(),
                    modified: metadata.modified().unwrap(),
                    folder_cover: None,
                },
                dir.path(),
            )
            .unwrap();

            assert_eq!(imported.track.title, "Title to keep", "{name}");
            assert_eq!(imported.track.lyrics.as_deref(), expected, "{name}");
            assert_eq!(imported.track.timed_lyrics, None, "{name}");
        }
    }
}

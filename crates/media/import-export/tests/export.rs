//! `export` on the normalized copies of real files.

use std::fs;
use std::path::{Path, PathBuf};

use lofty::picture::PictureType;
use lofty::prelude::{Accessor, TaggedFileExt};
use lofty::tag::ItemKey;
use tape_core::import::{ExportTags, Source};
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
        artist_sort: Some("Artist, Edited".into()),
        album_artist_sort: Some("Various sort".into()),
        album: Some("Edited Album".into()),
        album_artist: Some("Various".into()),
        track_number: Some(7),
        disc_number: Some(2),
        year: Some(1999),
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
        ("sine.ogg", "ogg"),
        ("sine.opus", "opus"),
        ("sine.wav", "wav"),
    ] {
        let audio = stored(fixture, dir.path());
        let before = fs::read(&audio).unwrap();

        let path = export(
            &audio,
            dir.path(),
            "07 Edited Title",
            &tags(Some(cover.clone())),
        )
        .unwrap_or_else(|error| panic!("{fixture}: {error}"));

        assert_eq!(
            path,
            dir.path().join(format!("07 Edited Title.{extension}"))
        );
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
            Some("Various sort"),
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
        fs::remove_file(path).unwrap();
    }
}

#[test]
fn export_never_replaces_an_existing_file() {
    let dir = tempfile::tempdir().unwrap();
    let audio = stored("sine.flac", dir.path());
    let taken = dir.path().join("Song.flac");
    fs::write(&taken, b"the user's own file").unwrap();

    let first = export(&audio, dir.path(), "Song", &tags(None)).unwrap();
    let second = export(&audio, dir.path(), "Song", &tags(None)).unwrap();

    assert_eq!(first, dir.path().join("Song (2).flac"));
    assert_eq!(second, dir.path().join("Song (3).flac"));
    assert_eq!(fs::read(&taken).unwrap(), b"the user's own file");
}

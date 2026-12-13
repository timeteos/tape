//! `list` and `prepare` on real files (ADR 0006).

use std::fs;
use std::path::{Path, PathBuf};

use lofty::config::WriteOptions;
use lofty::picture::{MimeType, Picture, PictureType};
use lofty::prelude::{Accessor, TagExt};
use lofty::tag::{Tag, TagType};
use tape_core::TrackArtists;
use tape_core::import::{ImportError, Source};
use tape_import_export::{measure, prepare, scan};

const JPEG: &[u8] = &[0xff, 0xd8, 0xff, 0xe0, 1, 2, 3, 4];
const PNG: &[u8] = &[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, 9, 9];

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

fn source(path: &Path) -> Source {
    let metadata = fs::metadata(path).unwrap();
    Source {
        path: path.to_owned(),
        size: metadata.len(),
        modified: metadata.modified().unwrap(),
        folder_cover: None,
    }
}

fn files_in(dir: &Path) -> Vec<PathBuf> {
    let mut files: Vec<_> = fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    files.sort();
    files
}

#[test]
fn list_finds_audio_files_sorted_with_the_cover_of_their_folder() {
    let root = tempfile::tempdir().unwrap();
    let album = root.path().join("Album");
    let disc = album.join("CD2");
    fs::create_dir_all(&disc).unwrap();
    fs::write(album.join("02.flac"), b"").unwrap();
    fs::write(album.join("01.MP3"), b"").unwrap();
    fs::write(album.join("notes.txt"), b"").unwrap();
    fs::write(album.join("front.png"), PNG).unwrap();
    fs::write(album.join("cover.jpg"), JPEG).unwrap();
    fs::write(album.join("scan.jpg"), JPEG).unwrap();
    fs::write(disc.join("01.wma"), b"").unwrap();
    fs::write(album.join("03.ogg"), b"").unwrap();

    let plan = scan(&[root.path().to_path_buf()]).unwrap();
    let sources = plan.sources;

    let album = album.canonicalize().unwrap();
    let paths: Vec<_> = sources.iter().map(|source| source.path.clone()).collect();
    assert_eq!(paths, [album.join("01.MP3"), album.join("02.flac")]);
    assert_eq!(sources[0].folder_cover, Some(album.join("cover.jpg")));
    assert_eq!(sources[1].folder_cover, Some(album.join("cover.jpg")));
    assert_eq!(sources[0].size, 0);
    // A format that cannot be imported is listed apart, with its name.
    assert_eq!(
        plan.unsupported,
        [
            (album.join("03.ogg"), "Ogg"),
            (album.join("CD2/01.wma"), "WMA")
        ]
    );
}

#[test]
fn list_of_a_single_file_finds_its_folder_cover() {
    let root = tempfile::tempdir().unwrap();
    fs::copy(fixture("sine.flac"), root.path().join("song.flac")).unwrap();
    fs::write(root.path().join("folder.png"), PNG).unwrap();

    let sources = scan(&[root.path().join("song.flac")]).unwrap().sources;

    let root = root.path().canonicalize().unwrap();
    assert_eq!(sources.len(), 1);
    assert_eq!(sources[0].path, root.join("song.flac"));
    assert_eq!(sources[0].folder_cover, Some(root.join("folder.png")));
}

#[test]
fn prepare_writes_the_copy_and_the_embedded_cover_named_by_their_hash() {
    let dir = tempfile::tempdir().unwrap();
    let scratch = tempfile::tempdir().unwrap();
    let path = dir.path().join("track.flac");
    fs::copy(fixture("sine.flac"), &path).unwrap();
    let mut tag = Tag::new(TagType::VorbisComments);
    tag.set_title(" Hyper-Ballad ".to_owned());
    tag.set_artist("Björk".to_owned());
    tag.set_album("Post".to_owned());
    tag.set_track(2);
    tag.insert_text(lofty::tag::ItemKey::Year, "1995".to_owned());
    tag.push_picture(
        Picture::unchecked(PNG.to_vec())
            .pic_type(PictureType::CoverFront)
            .mime_type(MimeType::Png)
            .build(),
    );
    tag.save_to_path(&path, WriteOptions::default()).unwrap();
    let mut source = source(&path);
    // An embedded cover wins over the folder's.
    fs::write(dir.path().join("cover.jpg"), JPEG).unwrap();
    source.folder_cover = Some(dir.path().join("cover.jpg"));

    let prepared = prepare(&source, scratch.path()).unwrap();

    let audio = fs::read(&prepared.audio.path).unwrap();
    assert_eq!(prepared.audio.blob.0, *blake3::hash(&audio).as_bytes());
    assert_eq!(prepared.audio.size, audio.len() as u64);
    assert_eq!(prepared.audio.extension, "flac");
    assert!(audio.len() < fs::metadata(&path).unwrap().len() as usize);
    assert_eq!(prepared.track.blob, prepared.audio.blob);
    assert_eq!(prepared.track.size, prepared.audio.size);
    assert_eq!(prepared.track.title, "Hyper-Ballad");
    assert_eq!(prepared.track.artists, TrackArtists::one("Björk"));
    assert_eq!(prepared.track.album.as_deref(), Some("Post"));
    assert_eq!(prepared.track.track_number, Some(2));
    assert_eq!(prepared.track.year, Some(1995));
    assert_eq!(prepared.track.duration_seconds, 1);

    let cover = prepared.cover.unwrap();
    assert_eq!(fs::read(&cover.path).unwrap(), PNG);
    assert_eq!(cover.blob.0, *blake3::hash(PNG).as_bytes());
    assert_eq!(cover.extension, "png");
    assert_eq!(files_in(scratch.path()).len(), 2);
}

#[test]
fn prepare_names_an_untagged_file_after_it_and_takes_its_folder_cover() {
    let dir = tempfile::tempdir().unwrap();
    let scratch = tempfile::tempdir().unwrap();
    let path = dir.path().join("Some Song.mp3");
    fs::copy(fixture("sine.mp3"), &path).unwrap();
    fs::write(dir.path().join("cover.jpg"), JPEG).unwrap();
    let mut source = source(&path);
    source.folder_cover = Some(dir.path().join("cover.jpg"));

    let prepared = prepare(&source, scratch.path()).unwrap();

    assert_eq!(prepared.track.title, "Some Song");
    assert!(prepared.track.artists.is_empty());
    assert_eq!(prepared.track.duration_seconds, 1);
    assert_eq!(prepared.audio.extension, "mp3");
    let cover = prepared.cover.unwrap();
    assert_eq!(cover.extension, "jpg");
    assert_eq!(fs::read(cover.path).unwrap(), JPEG);
}

#[test]
fn the_format_is_told_by_the_content_not_the_extension() {
    let dir = tempfile::tempdir().unwrap();
    let scratch = tempfile::tempdir().unwrap();
    let path = dir.path().join("actually-flac.mp3");
    fs::copy(fixture("sine.flac"), &path).unwrap();

    let prepared = prepare(&source(&path), scratch.path()).unwrap();

    assert_eq!(prepared.audio.extension, "flac");
}

#[test]
fn prepare_reads_duration_from_the_copy_when_the_source_probe_fails() {
    let dir = tempfile::tempdir().unwrap();
    let scratch = tempfile::tempdir().unwrap();
    let path = dir.path().join("prefixed.wav");
    // The normalizer strips the ID3 prefix. The WAV reader expects RIFF at byte zero.
    let mut bytes = b"ID3\x03\0\0\0\0\0\0".to_vec();
    bytes.extend(fs::read(fixture("sine.wav")).unwrap());
    fs::write(&path, bytes).unwrap();
    assert!(tape_import_export::audio_properties(&path).is_none());

    let prepared = prepare(&source(&path), scratch.path()).unwrap();

    assert_eq!(prepared.track.duration_seconds, 1);
    assert_eq!(prepared.track.title, "prefixed");
}

#[test]
fn audio_without_duration_is_rejected_and_its_scratch_copy_is_removed() {
    let dir = tempfile::tempdir().unwrap();
    let scratch = tempfile::tempdir().unwrap();
    let path = dir.path().join("empty.wav");
    // Mono PCM WAV with a valid format header and an empty data chunk.
    let wav = b"RIFF\x24\0\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0\x44\xac\0\0\x88\x58\x01\0\x02\0\x10\0data\0\0\0\0";
    fs::write(&path, wav).unwrap();

    let error = prepare(&source(&path), scratch.path()).unwrap_err();

    assert!(matches!(error, ImportError::Failed(message) if message.contains("audio duration")));
    assert!(files_in(scratch.path()).is_empty());
}

#[test]
fn a_refused_file_leaves_nothing_in_the_scratch_folder() {
    let dir = tempfile::tempdir().unwrap();
    let scratch = tempfile::tempdir().unwrap();
    let path = dir.path().join("fake.mp3");
    fs::write(&path, b"not audio, whatever the name says").unwrap();

    let error = prepare(&source(&path), scratch.path()).unwrap_err();

    assert!(matches!(error, ImportError::Unsupported(_)), "{error}");
    assert!(files_in(scratch.path()).is_empty());
}

#[test]
fn measure_gives_the_loudness_of_what_it_can_decode() {
    // A sine of amplitude 0.125: about -21.8 LUFS.
    for name in ["sine.flac", "sine.mp3", "sine.wav"] {
        let lufs = measure(&fixture(name))
            .unwrap()
            .map(|loudness| loudness.lufs());
        assert!(
            lufs.is_some_and(|lufs| (-24.0..-20.0).contains(&lufs)),
            "{name}: {lufs:?}"
        );
    }
    // A file that cannot be opened has no verdict.
    assert!(measure(&fixture("missing.flac")).is_err());
}

#[test]
fn prepare_reads_the_loudness_from_the_gain_tags_and_never_decodes() {
    use lofty::tag::ItemKey;
    let dir = tempfile::tempdir().unwrap();
    let scratch = tempfile::tempdir().unwrap();
    let tagged = |name: &str, tag_type: TagType, key: ItemKey, value: &str| {
        let path = dir.path().join(name);
        fs::copy(fixture(name), &path).unwrap();
        let mut tag = Tag::new(tag_type);
        tag.insert_text(key, value.to_owned());
        tag.save_to_path(&path, WriteOptions::default()).unwrap();
        let prepared = prepare(&source(&path), scratch.path()).unwrap();
        prepared.track.loudness.map(|loudness| loudness.lufs())
    };
    let near = |found: Option<f64>, expected: f64| {
        assert!((found.unwrap() - expected).abs() < 0.01, "{found:?}")
    };
    near(
        tagged(
            "sine.flac",
            TagType::VorbisComments,
            ItemKey::ReplayGainTrackGain,
            "-6.52 dB",
        ),
        -11.48,
    );
    near(
        tagged(
            "sine.mp3",
            TagType::Id3v2,
            ItemKey::ReplayGainTrackGain,
            "+2.00 dB",
        ),
        -20.0,
    );
    // An untagged file is not measured: no loudness.
    let untagged = prepare(&source(&fixture("sine.wav")), scratch.path()).unwrap();
    assert_eq!(untagged.track.loudness, None);
}

#[test]
fn measure_gives_silence_no_loudness() {
    let dir = tempfile::tempdir().unwrap();
    let data = vec![0u8; 8000 * 2];
    let mut wav = Vec::new();
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36 + data.len() as u32).to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    for field in [16u32, 0x0001_0001, 8000, 16_000, 0x0010_0002] {
        wav.extend_from_slice(&field.to_le_bytes());
    }
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&(data.len() as u32).to_le_bytes());
    wav.extend_from_slice(&data);
    let path = dir.path().join("silence.wav");
    fs::write(&path, wav).unwrap();

    assert_eq!(measure(&path).unwrap(), None);
}

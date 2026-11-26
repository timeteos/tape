//! `list` and `prepare` on real files (ADR 0006).

use std::fs;
use std::path::{Path, PathBuf};

use lofty::config::WriteOptions;
use lofty::picture::{MimeType, Picture, PictureType};
use lofty::prelude::{Accessor, TagExt};
use lofty::tag::{Tag, TagType};
use tape_core::import::{ImportError, Source};
use tape_import_export::{prepare, scan};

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

    let sources = scan(root.path()).unwrap().sources;

    let album = album.canonicalize().unwrap();
    let paths: Vec<_> = sources.iter().map(|source| source.path.clone()).collect();
    assert_eq!(
        paths,
        [
            album.join("01.MP3"),
            album.join("02.flac"),
            album.join("CD2/01.wma")
        ]
    );
    assert_eq!(sources[0].folder_cover, Some(album.join("cover.jpg")));
    assert_eq!(sources[1].folder_cover, Some(album.join("cover.jpg")));
    assert_eq!(sources[2].folder_cover, None);
    assert_eq!(sources[0].size, 0);
}

#[test]
fn list_of_a_single_file_finds_its_folder_cover() {
    let root = tempfile::tempdir().unwrap();
    fs::copy(fixture("sine.flac"), root.path().join("song.flac")).unwrap();
    fs::write(root.path().join("folder.png"), PNG).unwrap();

    let sources = scan(&root.path().join("song.flac")).unwrap().sources;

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
    assert_eq!(prepared.track.artist, "Björk");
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
    assert_eq!(prepared.track.artist, "Unknown Artist");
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
    let path = dir.path().join("actually-ogg.mp3");
    fs::copy(fixture("sine.ogg"), &path).unwrap();

    let prepared = prepare(&source(&path), scratch.path()).unwrap();

    assert_eq!(prepared.audio.extension, "ogg");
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
fn selected_artwork_is_decoded_bounded_and_hashed_before_editing() {
    use image::{DynamicImage, ImageFormat};
    let dir = tempfile::tempdir().unwrap();
    let scratch = dir.path().join("scratch");
    let bad = dir.path().join("bad.jpg");
    fs::write(&bad, JPEG).unwrap();
    assert!(tape_import_export::prepare_image(&bad, &scratch).is_err());
    assert!(files_in(&scratch).is_empty());
    let path = dir.path().join("cover.png");
    DynamicImage::new_rgb8(2, 2)
        .save_with_format(&path, ImageFormat::Png)
        .unwrap();
    let prepared = tape_import_export::prepare_image(&path, &scratch).unwrap();
    assert_eq!(prepared.extension, "png");
    assert_eq!(prepared.size, fs::metadata(&path).unwrap().len());
    assert_eq!(fs::read(&prepared.path).unwrap(), fs::read(&path).unwrap());
    assert_eq!(
        prepared.blob,
        tape_core::BlobId(*blake3::hash(&fs::read(&path).unwrap()).as_bytes())
    );
    let large = dir.path().join("oversize.png");
    let file = fs::File::create(&large).unwrap();
    file.set_len(32 * 1024 * 1024 + 1).unwrap();
    assert!(tape_import_export::prepare_image(&large, &scratch).is_err());
}

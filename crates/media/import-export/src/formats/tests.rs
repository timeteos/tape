//! The copies, on real files of every format (`tests/fixtures`, made by
//! `make.sh`): tagged as a tagger would (with `lofty`), they must give the
//! same copy as untagged, and the copy must decode.

use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::process::Command;

use lofty::config::WriteOptions;
use lofty::picture::{MimeType, Picture, PictureType};
use lofty::prelude::{Accessor, TagExt};
use lofty::tag::{ItemKey, Tag, TagType};
use tape_core::import::ImportError;

use super::{Format, normalize};

/// Every fixture, its format, and the tags a tagger may write into it.
const FIXTURES: &[(&str, Format, &[TagType])] = &[
    ("sine.flac", Format::Flac, &[TagType::VorbisComments]),
    (
        "sine.mp3",
        Format::Mp3,
        &[TagType::Id3v2, TagType::Ape, TagType::Id3v1],
    ),
    ("sine.m4a", Format::Mp4, &[TagType::Mp4Ilst]),
    ("sine-faststart.m4a", Format::Mp4, &[TagType::Mp4Ilst]),
    ("sine-alac.m4a", Format::Mp4, &[TagType::Mp4Ilst]),
    ("sine.ogg", Format::Vorbis, &[TagType::VorbisComments]),
    ("sine.opus", Format::Opus, &[TagType::VorbisComments]),
    (
        "sine.wav",
        Format::Wav,
        &[TagType::Id3v2, TagType::RiffInfo],
    ),
];

/// A 1×1 PNG.
const PNG: &[u8] = &[
    0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1f, 0x15, 0xc4,
    0x89, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9c, 0x63, 0x60, 0x00, 0x00, 0x00,
    0x02, 0x00, 0x01, 0x54, 0xa2, 0x4f, 0x5f, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4e, 0x44, 0xae,
    0x42, 0x60, 0x82,
];

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

fn copy_of(bytes: &[u8]) -> Result<(Format, Vec<u8>), ImportError> {
    let mut out = Vec::new();
    let format = normalize(&mut Cursor::new(bytes), &mut out)?;
    Ok((format, out))
}

/// `name` copied into `dir` and tagged with `tag_types`: title, artist, a
/// cover, a comment, as long as `filler`.
fn tagged(dir: &Path, name: &str, tag_types: &[TagType], title: &str, filler: usize) -> Vec<u8> {
    let path = dir.join(format!("{title}-{name}"));
    fs::copy(fixture(name), &path).unwrap();
    for &tag_type in tag_types {
        let mut tag = Tag::new(tag_type);
        tag.set_title(title.to_owned());
        tag.set_artist("Someone".to_owned());
        tag.set_album("Somewhere".to_owned());
        tag.insert_text(ItemKey::Comment, "x".repeat(filler));
        if !matches!(tag_type, TagType::Id3v1 | TagType::RiffInfo | TagType::Ape) {
            tag.push_picture(
                Picture::unchecked(PNG.to_vec())
                    .pic_type(PictureType::CoverFront)
                    .mime_type(MimeType::Png)
                    .build(),
            );
        }
        tag.save_to_path(&path, WriteOptions::default())
            .unwrap_or_else(|error| panic!("tagging {name} with {tag_type:?}: {error}"));
    }
    fs::read(path).unwrap()
}

#[test]
fn every_format_is_recognised_by_its_content() {
    for (name, format, _) in FIXTURES {
        let (found, _) = copy_of(&fs::read(fixture(name)).unwrap()).unwrap();
        assert_eq!(found, *format, "{name}");
    }
}

#[test]
fn files_that_differ_only_by_their_tags_give_the_same_copy() {
    let dir = tempfile::tempdir().unwrap();
    for (name, _, tag_types) in FIXTURES {
        let plain = fs::read(fixture(name)).unwrap();
        let one = tagged(dir.path(), name, tag_types, "one", 10);
        let other = tagged(dir.path(), name, tag_types, "other", 5000);
        assert_ne!(one, plain, "{name}: tagging changed nothing");
        assert_ne!(one, other, "{name}: tagging changed nothing");

        let (_, copy) = copy_of(&plain).unwrap();
        assert_eq!(copy_of(&one).unwrap().1, copy, "{name} tagged once");
        assert_eq!(copy_of(&other).unwrap().1, copy, "{name} tagged again");
    }
}

#[test]
fn the_copy_of_a_copy_is_the_same_copy() {
    for (name, _, _) in FIXTURES {
        let (_, copy) = copy_of(&fs::read(fixture(name)).unwrap()).unwrap();
        assert_eq!(copy_of(&copy).unwrap().1, copy, "{name}");
    }
}

#[test]
fn the_copy_of_a_tagged_file_decodes_whole() {
    let dir = tempfile::tempdir().unwrap();
    for (name, format, tag_types) in FIXTURES {
        let file = tagged(dir.path(), name, tag_types, "one", 100);
        let (_, copy) = copy_of(&file).unwrap();
        let (frames, rate) = decode(&copy, format.extension());
        // One second of audio, give or take the encoder's padding.
        if let Some(frames) = frames {
            assert!(
                frames >= u64::from(rate) * 9 / 10 && frames <= u64::from(rate) * 12 / 10,
                "{name}: {frames} frames at {rate} Hz"
            );
        }
        ffmpeg_decodes(dir.path(), name, &copy);
    }
}

#[test]
fn the_copy_has_no_metadata_left() {
    let dir = tempfile::tempdir().unwrap();
    for (name, _, tag_types) in FIXTURES {
        let (_, copy) = copy_of(&tagged(dir.path(), name, tag_types, "Findable", 100)).unwrap();
        for needle in [&b"Findable"[..], b"Someone", b"Somewhere", &PNG[..16]] {
            assert!(
                !copy.windows(needle.len()).any(|window| window == needle),
                "{name}: {:?} left in the copy",
                String::from_utf8_lossy(needle)
            );
        }
    }
}

#[test]
fn an_id3_tag_before_flac_is_dropped() {
    let plain = fs::read(fixture("sine.flac")).unwrap();
    let mut tagged = b"ID3\x04\x00\x00\x00\x00\x00\x0a".to_vec();
    tagged.extend_from_slice(&[0; 10]);
    tagged.extend_from_slice(&plain);
    assert_eq!(copy_of(&tagged).unwrap(), copy_of(&plain).unwrap());
}

#[test]
fn junk_between_an_id3_tag_and_the_first_mp3_frame_is_dropped() {
    let plain = fs::read(fixture("sine.mp3")).unwrap();
    let mut tagged = b"ID3\x04\x00\x00\x00\x00\x00\x00".to_vec();
    tagged.extend_from_slice(&[0; 300]);
    tagged.extend_from_slice(&plain);
    assert_eq!(copy_of(&tagged).unwrap(), copy_of(&plain).unwrap());
}

#[test]
fn other_files_are_refused_as_unsupported() {
    let refused = |bytes: &[u8]| matches!(copy_of(bytes), Err(ImportError::Unsupported(_)));
    assert!(refused(b"just some text, not audio at all"));
    assert!(refused(&[]));
    assert!(refused(PNG));
    assert!(refused(&[0xff; 4096]));
    // Ogg FLAC: an Ogg stream that is neither Vorbis nor Opus.
    let mut ogg = fs::read(fixture("sine.ogg")).unwrap();
    let at = ogg
        .windows(7)
        .position(|window| window == b"\x01vorbis")
        .unwrap();
    ogg[at..at + 7].copy_from_slice(b"\x7fFLAC\x01\x00");
    assert!(matches!(
        copy_of(&ogg),
        Err(ImportError::Failed(_)) | Err(ImportError::Unsupported(_))
    ));
}

#[test]
fn a_file_cut_in_its_headers_is_refused_as_damaged() {
    for (name, _, _) in FIXTURES {
        let bytes = fs::read(fixture(name)).unwrap();
        let cut = match *name {
            // MP4: the index comes last; cut in it.
            "sine.m4a" | "sine-alac.m4a" => bytes.len() - 40,
            _ => 30,
        };
        assert!(
            copy_of(&bytes[..cut]).is_err(),
            "{name} cut at {cut} was accepted"
        );
    }
}

/// The frames decoded and the sample rate (frames are `None` for Opus,
/// which symphonia does not decode: only demuxed).
fn decode(bytes: &[u8], extension: &str) -> (Option<u64>, u32) {
    use symphonia::core::codecs::DecoderOptions;
    use symphonia::core::errors::Error;
    use symphonia::core::formats::FormatOptions;
    use symphonia::core::io::MediaSourceStream;
    use symphonia::core::meta::MetadataOptions;
    use symphonia::core::probe::Hint;

    let stream = MediaSourceStream::new(Box::new(Cursor::new(bytes.to_vec())), Default::default());
    let mut hint = Hint::new();
    hint.with_extension(extension);
    let mut reader = symphonia::default::get_probe()
        .format(
            &hint,
            stream,
            &FormatOptions::default(),
            &MetadataOptions::default(),
        )
        .unwrap_or_else(|error| panic!("{extension}: {error}"))
        .format;
    let track = reader.default_track().unwrap().clone();
    let rate = track.codec_params.sample_rate.unwrap_or(48_000);
    let mut decoder = symphonia::default::get_codecs()
        .make(&track.codec_params, &DecoderOptions::default())
        .ok();
    let mut frames = 0;
    let mut packets = 0;
    loop {
        match reader.next_packet() {
            Ok(packet) if packet.track_id() == track.id => {
                packets += 1;
                if let Some(decoder) = decoder.as_mut() {
                    frames += decoder
                        .decode(&packet)
                        .unwrap_or_else(|error| panic!("{extension}: {error}"))
                        .frames() as u64;
                }
            }
            Ok(_) => {}
            Err(Error::IoError(error)) if error.kind() == std::io::ErrorKind::UnexpectedEof => {
                break;
            }
            Err(error) => panic!("{extension}: {error}"),
        }
    }
    assert!(packets > 0, "{extension}: no packet");
    match decoder {
        Some(_) => (Some(frames), rate),
        None => {
            assert_eq!(extension, "opus", "no decoder for {extension}");
            (None, rate)
        }
    }
}

/// ffmpeg decodes the copy without a word, if it is installed (it is the
/// only check of Opus audio).
fn ffmpeg_decodes(dir: &Path, name: &str, copy: &[u8]) {
    let path = dir.join(format!("copy-{name}"));
    fs::write(&path, copy).unwrap();
    let Ok(output) = Command::new("ffmpeg")
        .args(["-v", "error", "-i"])
        .arg(&path)
        .args(["-f", "null", "-"])
        .output()
    else {
        eprintln!("ffmpeg not found: {name} only checked with symphonia");
        return;
    };
    assert!(
        output.status.success() && output.stderr.is_empty(),
        "{name}: ffmpeg says {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn the_pages_of_an_ogg_copy_are_numbered_in_order_and_checksummed() {
    let dir = tempfile::tempdir().unwrap();
    for name in ["sine.ogg", "sine.opus"] {
        let file = tagged(dir.path(), name, &[TagType::VorbisComments], "one", 70_000);
        let (_, copy) = copy_of(&file).unwrap();
        let mut pages = super::ogg::pages(Cursor::new(copy));
        let mut count = 0u32;
        while let Some(page) = pages.next().unwrap() {
            assert_eq!(page.sequence(), count, "{name}");
            count += 1;
        }
        assert!(count > 8, "{name}: {count} pages");
    }
}

/// A crafted MP4 nesting boxes deeply is refused, not a stack overflow.
#[test]
fn an_mp4_nesting_boxes_without_end_is_refused() {
    let depth = 10_000;
    let mut nested = Vec::new();
    for _ in 0..depth {
        let mut outer = ((nested.len() + 8) as u32).to_be_bytes().to_vec();
        outer.extend_from_slice(b"trak");
        outer.extend_from_slice(&nested);
        nested = outer;
    }
    let mut file = b"\0\0\0\x10ftypM4A \0\0\0\0".to_vec();
    file.extend_from_slice(&((nested.len() + 8) as u32).to_be_bytes());
    file.extend_from_slice(b"moov");
    file.extend_from_slice(&nested);
    file.extend_from_slice(b"\0\0\0\x10mdat01234567");
    assert!(copy_of(&file).is_err());
}

/// An `ftyp` box claiming to be huge is refused before anything is read
/// into memory: the file below is 2 GB of zeros around a real index and
/// audio, never held whole.
#[test]
fn an_mp4_with_a_huge_ftyp_is_refused() {
    let real = fs::read(fixture("sine.m4a")).unwrap();
    let ftyp = u32::from_be_bytes(real[..4].try_into().unwrap()) as usize;
    let huge: u32 = 2_000_000_000;
    let mut head = huge.to_be_bytes().to_vec();
    head.extend_from_slice(&real[4..ftyp]);
    let mut file = Sparse {
        parts: vec![(0, head), (u64::from(huge), real[ftyp..].to_vec())],
        len: u64::from(huge) + (real.len() - ftyp) as u64,
        pos: 0,
    };
    let error = normalize(&mut file, &mut std::io::sink()).unwrap_err();
    assert!(error.to_string().contains("ftyp"), "{error}");
}

/// A file of `len` bytes, zero but for `parts` (offset, bytes).
struct Sparse {
    parts: Vec<(u64, Vec<u8>)>,
    len: u64,
    pos: u64,
}

impl std::io::Read for Sparse {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let n = buf.len().min((self.len - self.pos.min(self.len)) as usize);
        for (i, byte) in buf[..n].iter_mut().enumerate() {
            let at = self.pos + i as u64;
            *byte = self
                .parts
                .iter()
                .find(|(start, bytes)| at >= *start && at < start + bytes.len() as u64)
                .map_or(0, |(start, bytes)| bytes[(at - start) as usize]);
        }
        self.pos += n as u64;
        Ok(n)
    }
}

impl std::io::Seek for Sparse {
    fn seek(&mut self, from: std::io::SeekFrom) -> std::io::Result<u64> {
        self.pos = match from {
            std::io::SeekFrom::Start(at) => at,
            std::io::SeekFrom::End(back) => self.len.saturating_add_signed(back),
            std::io::SeekFrom::Current(by) => self.pos.saturating_add_signed(by),
        };
        Ok(self.pos)
    }
}

/// A WAV whose last chunk lacks its padding byte is read, not overrun.
#[test]
fn a_wav_without_its_last_padding_byte_is_read() {
    let plain = fs::read(fixture("sine.wav")).unwrap();
    let mut file = plain.clone();
    file.extend_from_slice(b"LIST\x01\0\0\0x");
    assert_eq!(copy_of(&file).unwrap(), copy_of(&plain).unwrap());
}

//! One source made ready: its normalized copy and its cover written into
//! the app's scratch folder, hashed as they are written, and the fields of
//! its track.

use std::fs::{self, File};
use std::io::{self, BufReader, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use tape_core::import::{ImportError, Prepared, PreparedFile, Source};
use tape_core::ops::{BlobId, NewTrack};

use crate::{formats, tags};

/// A folder cover larger than this is not a cover.
pub(crate) const MAX_COVER: u64 = 32 * 1024 * 1024;
const BUFFER: usize = 256 * 1024;

/// Reads `source` (without changing it) and writes its normalized copy, and
/// its cover if any, into `scratch`. Blocking: the app calls it on a thread
/// of its own, and nothing in it waits on another thread.
pub fn prepare(source: &Source, scratch: &Path) -> Result<Prepared, ImportError> {
    let input = File::open(&source.path).map_err(|error| {
        ImportError::Failed(format!("cannot open {}: {error}", source.path.display()))
    })?;
    let mut input = BufReader::with_capacity(BUFFER, input);
    let mut copy = Scratch::create(scratch)?;
    let format = formats::normalize(&mut input, &mut copy.writer)?;
    let fields = tags::read(&source.path);
    copy.writer.flush().map_err(write_error)?;
    let duration_seconds = fields
        .duration_seconds
        .or_else(|| tags::audio_duration(&copy.path))
        .ok_or_else(|| {
            ImportError::Failed(format!(
                "cannot determine the audio duration of {}",
                source.path.display()
            ))
        })?;
    let cover = match fields.picture {
        Some(bytes) => cover(&bytes, scratch)?,
        None => match &source.folder_cover {
            Some(path) => folder_cover(path, scratch)?,
            None => None,
        },
    };

    let audio = copy.finish(format.extension())?;
    Ok(Prepared {
        track: NewTrack {
            blob: audio.blob,
            size: audio.size,
            duration_seconds,
            title: fields.title,
            artist: fields.artist,
            album: fields.album,
            album_artist: fields.album_artist,
            artist_sort_name: fields.artist_sort_name,
            album_artist_sort_name: fields.album_artist_sort_name,
            track_number: fields.track_number,
            disc_number: fields.disc_number,
            year: fields.year,
        },
        audio,
        cover,
    })
}

/// A cover image file, if it is a readable image.
fn folder_cover(path: &Path, scratch: &Path) -> Result<Option<PreparedFile>, ImportError> {
    let Ok(file) = File::open(path) else {
        return Ok(None);
    };
    let mut bytes = Vec::new();
    if io::Read::read_to_end(&mut io::Read::take(file, MAX_COVER + 1), &mut bytes).is_err()
        || bytes.len() as u64 > MAX_COVER
    {
        return Ok(None);
    }
    cover(&bytes, scratch)
}

/// `bytes` written as a cover, if they are an image.
fn cover(bytes: &[u8], scratch: &Path) -> Result<Option<PreparedFile>, ImportError> {
    image_extension(bytes)
        .map(|extension| write_cover(bytes, extension, scratch))
        .transpose()
}

fn write_cover(
    bytes: &[u8],
    extension: &'static str,
    scratch: &Path,
) -> Result<PreparedFile, ImportError> {
    let mut file = Scratch::create(scratch)?;
    file.writer.write_all(bytes).map_err(write_error)?;
    file.finish(extension)
}

fn image_extension(bytes: &[u8]) -> Option<&'static str> {
    match bytes {
        [0xff, 0xd8, 0xff, ..] => Some("jpg"),
        [0x89, b'P', b'N', b'G', ..] => Some("png"),
        [b'G', b'I', b'F', b'8', ..] => Some("gif"),
        [
            b'R',
            b'I',
            b'F',
            b'F',
            _,
            _,
            _,
            _,
            b'W',
            b'E',
            b'B',
            b'P',
            ..,
        ] => Some("webp"),
        _ => None,
    }
}

/// A file being written in the scratch folder, under a name of its own.
/// Deleted if dropped before [`Scratch::finish`].
struct Scratch {
    path: PathBuf,
    writer: Hashing<BufWriter<File>>,
    done: bool,
}

impl Scratch {
    fn create(scratch: &Path) -> Result<Self, ImportError> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let name = format!(
            "{}-{}.part",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        );
        let path = scratch.join(name);
        let file = File::create_new(&path).map_err(|error| {
            ImportError::Failed(format!("cannot write {}: {error}", path.display()))
        })?;
        Ok(Self {
            path,
            writer: Hashing {
                inner: BufWriter::with_capacity(BUFFER, file),
                hasher: blake3::Hasher::new(),
                size: 0,
            },
            done: false,
        })
    }

    fn finish(mut self, extension: &'static str) -> Result<PreparedFile, ImportError> {
        self.writer.inner.flush().map_err(write_error)?;
        self.done = true;
        Ok(PreparedFile {
            path: self.path.clone(),
            blob: BlobId(*self.writer.hasher.finalize().as_bytes()),
            size: self.writer.size,
            extension,
        })
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        if !self.done {
            let _ = fs::remove_file(&self.path);
        }
    }
}

/// A writer that hashes and counts what goes through it.
struct Hashing<W> {
    inner: W,
    hasher: blake3::Hasher,
    size: u64,
}

impl<W: Write> Write for Hashing<W> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let written = self.inner.write(buf)?;
        self.hasher.update(&buf[..written]);
        self.size += written as u64;
        Ok(written)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

fn write_error(error: io::Error) -> ImportError {
    ImportError::Failed(format!("cannot write: {error}"))
}

/// A cover the user chose for a metadata edit, copied to `scratch`: a JPEG,
/// PNG, GIF or WebP file under 32 MiB that decodes within bounded
/// dimensions and memory.
pub fn prepare_image(path: &Path, scratch: &Path) -> Result<PreparedFile, ImportError> {
    fs::create_dir_all(scratch).map_err(write_error)?;
    let (bytes, extension, _) = read_artwork(path)?;
    write_cover(&bytes, extension, scratch)
}

pub(crate) fn read_artwork(
    path: &Path,
) -> Result<(Vec<u8>, &'static str, image::DynamicImage), ImportError> {
    let read_error = |error: io::Error| ImportError::Failed(format!("cannot read: {error}"));
    let file = File::open(path).map_err(read_error)?;
    let mut bytes = Vec::new();
    io::Read::read_to_end(&mut io::Read::take(file, MAX_COVER + 1), &mut bytes)
        .map_err(read_error)?;
    let Some(extension) = image_extension(&bytes).filter(|_| bytes.len() as u64 <= MAX_COVER)
    else {
        return Err(ImportError::Failed(
            "Choose a JPEG, PNG, GIF or WebP image smaller than 32 MiB".into(),
        ));
    };
    let mut reader = image::ImageReader::new(io::Cursor::new(&bytes))
        .with_guessed_format()
        .map_err(read_error)?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(10_000);
    limits.max_image_height = Some(10_000);
    limits.max_alloc = Some(128 * 1024 * 1024);
    reader.limits(limits);
    let image = reader
        .decode()
        .map_err(|e| ImportError::Failed(format!("Invalid artwork: {e}")))?;
    Ok((bytes, extension, image))
}

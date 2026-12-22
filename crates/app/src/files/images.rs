//! A picture the user chose (a track's cover, a tag's image) or the app
//! generated, made ready to place: checked, then copied into the scratch
//! folder under the hash of its bytes. Every device does this itself, with or
//! without an importer (ADR 0006): choosing a picture imports no music.

use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

use tape_core::BlobId;
use tape_core::import::PreparedFile;

use crate::AppError;

/// A picture larger than this is refused.
const MAX_PICTURE: u64 = 32 * 1024 * 1024;
/// The largest width and height a picture may decode to.
const MAX_SIDE: u32 = 10_000;
/// The most memory decoding a picture may take.
const MAX_DECODE: u64 = 128 * 1024 * 1024;

/// `path` copied into `scratch`: a JPEG, PNG, GIF or WebP file under 32 MiB
/// that decodes within bounded dimensions and memory. Blocking: the app
/// calls it on a thread of its own.
pub(crate) fn prepare(path: &Path, scratch: &Path) -> Result<PreparedFile, AppError> {
    let bytes = read(path)?;
    let Some(extension) = extension(&bytes) else {
        return Err(refused());
    };
    decode(&bytes, MAX_SIDE)?;
    store(&bytes, extension, scratch)
}

/// The side of a generated picture: a tag's picture is drawn at the size of
/// the largest place it is shown.
const GENERATED_SIDE: u32 = 512;

/// A new generated picture (random family and seed) as a PNG in `scratch`.
/// Blocking, like [`prepare`]: drawing takes up to a few hundred milliseconds.
pub(crate) fn generate(scratch: &Path) -> Result<PreparedFile, AppError> {
    use tape_generative_art::{Family, generate_image};
    let family = Family::ALL[rand::random_range(0..Family::ALL.len())];
    let picture = generate_image(family, rand::random(), GENERATED_SIDE);
    let mut bytes = Vec::new();
    picture
        .write_to(&mut io::Cursor::new(&mut bytes), image::ImageFormat::Png)
        .map_err(|error| AppError::Failed(format!("cannot encode the picture: {error}")))?;
    store(&bytes, "png", scratch)
}

fn store(bytes: &[u8], extension: &'static str, scratch: &Path) -> Result<PreparedFile, AppError> {
    fs::create_dir_all(scratch).map_err(write_error)?;
    let copy = scratch.join(scratch_name());
    let mut file = File::create_new(&copy).map_err(write_error)?;
    if let Err(error) = file.write_all(bytes).and_then(|()| file.sync_all()) {
        let _ = fs::remove_file(&copy);
        return Err(write_error(error));
    }
    Ok(PreparedFile {
        path: copy,
        blob: BlobId(*blake3::hash(bytes).as_bytes()),
        size: bytes.len() as u64,
        extension,
    })
}

fn read(path: &Path) -> Result<Vec<u8>, AppError> {
    let read_error =
        |error: io::Error| AppError::Invalid(format!("cannot read the picture: {error}"));
    let file = File::open(path).map_err(read_error)?;
    let mut bytes = Vec::new();
    file.take(MAX_PICTURE + 1)
        .read_to_end(&mut bytes)
        .map_err(read_error)?;
    if bytes.len() as u64 > MAX_PICTURE {
        return Err(refused());
    }
    Ok(bytes)
}

/// The largest side of a cover shown to the recipient of a share: the width of
/// a phone's screen, in pixels.
const OFFERED_SIDE: u32 = 1080;

/// The picture at `path` as a JPEG to send ahead of a share. Blocking.
pub(crate) fn offered(path: &Path) -> Result<Vec<u8>, AppError> {
    let mut picture = decode(&read(path)?, MAX_SIDE)?;
    if picture.width().max(picture.height()) > OFFERED_SIDE {
        picture = picture.thumbnail(OFFERED_SIDE, OFFERED_SIDE);
    }
    let mut jpeg = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 85)
        .encode_image(&picture.to_rgb8())
        .map_err(|error| AppError::Failed(format!("cannot encode the picture: {error}")))?;
    Ok(jpeg)
}

/// Whether another device may have made `bytes` with [`offered`]. Blocking.
pub(crate) fn is_offered(bytes: &[u8]) -> bool {
    extension(bytes) == Some("jpg") && decode(bytes, OFFERED_SIDE).is_ok()
}

/// Decodes the picture once, within limits: a file that only looks like an
/// image is refused here, not once it is shown.
fn decode(bytes: &[u8], side: u32) -> Result<image::DynamicImage, AppError> {
    let invalid =
        |error: &dyn std::fmt::Display| AppError::Invalid(format!("Invalid picture: {error}"));
    let mut reader = image::ImageReader::new(io::Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|error| invalid(&error))?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(side);
    limits.max_image_height = Some(side);
    limits.max_alloc = Some(MAX_DECODE);
    reader.limits(limits);
    reader.decode().map_err(|error| invalid(&error))
}

fn extension(bytes: &[u8]) -> Option<&'static str> {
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

fn refused() -> AppError {
    AppError::Invalid("Choose a JPEG, PNG, GIF or WebP image smaller than 32 MiB".into())
}

fn write_error(error: io::Error) -> AppError {
    AppError::Failed(format!("cannot write the picture: {error}"))
}

/// A name of its own in the scratch folder, which imports share.
fn scratch_name() -> String {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    format!(
        "picture-{}-{}.part",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    )
}

#[cfg(test)]
mod tests;

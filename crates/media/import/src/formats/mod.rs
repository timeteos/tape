//! Normalized copies (ADR 0006, section 1): the audio of a file and what a
//! player needs to read it, without its metadata.
//!
//! One module per format. Each reads the source where it needs to and
//! writes the copy front to back, once: the copy is hashed as it is
//! written. The format is told by the content, never by the extension.

use std::io::{self, Read, Seek, SeekFrom, Write};

use tape_core::import::ImportError;

mod flac;
mod mp3;
mod mp4;
pub(crate) mod ogg;
mod wav;

#[cfg(test)]
mod tests;

/// The formats a copy can be made of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Flac,
    Mp3,
    Mp4,
    Vorbis,
    Opus,
    Wav,
}

impl Format {
    /// The extension of the copy.
    pub fn extension(self) -> &'static str {
        match self {
            Self::Flac => "flac",
            Self::Mp3 => "mp3",
            Self::Mp4 => "m4a",
            Self::Vorbis => "ogg",
            Self::Opus => "opus",
            Self::Wav => "wav",
        }
    }
}

/// Writes the normalized copy of `input` to `out`, and says its format.
pub fn normalize<R: Read + Seek>(
    input: &mut R,
    out: &mut impl Write,
) -> Result<Format, ImportError> {
    let len = input.seek(SeekFrom::End(0)).map_err(io_error)?;
    // ID3v2 tags belong to MP3, but taggers put them before FLAC files too.
    let start = skip_id3v2(input, 0, len)?;
    let mut head = [0u8; 12];
    let head = read_head(input, start, &mut head)?;

    if head.starts_with(b"fLaC") {
        flac::normalize(input, start, len, out)?;
        return Ok(Format::Flac);
    }
    if head.starts_with(b"OggS") {
        return ogg::normalize(input, start, len, out);
    }
    if head.len() == 12 && head.starts_with(b"RIFF") && &head[8..12] == b"WAVE" {
        wav::normalize(input, start, len, out)?;
        return Ok(Format::Wav);
    }
    if head.len() >= 8 && &head[4..8] == b"ftyp" {
        if start != 0 {
            // Its offsets count from the start of the file, tag included.
            return Err(ImportError::Unsupported(
                "an MP4 file behind an ID3 tag".to_owned(),
            ));
        }
        mp4::normalize(input, len, out)?;
        return Ok(Format::Mp4);
    }
    if mp3::normalize(input, start, len, out)? {
        return Ok(Format::Mp3);
    }
    Err(ImportError::Unsupported("unknown format".to_owned()))
}

/// The bytes at `pos`, as many as fit in `buf` (fewer at the end).
fn read_head<'a, R: Read + Seek>(
    input: &mut R,
    pos: u64,
    buf: &'a mut [u8],
) -> Result<&'a [u8], ImportError> {
    input.seek(SeekFrom::Start(pos)).map_err(io_error)?;
    let mut filled = 0;
    while filled < buf.len() {
        match input.read(&mut buf[filled..]) {
            Ok(0) => break,
            Ok(n) => filled += n,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => return Err(io_error(error)),
        }
    }
    Ok(&buf[..filled])
}

/// Reads exactly `buf.len()` bytes at `pos`.
fn read_at<R: Read + Seek>(input: &mut R, pos: u64, buf: &mut [u8]) -> Result<(), ImportError> {
    input.seek(SeekFrom::Start(pos)).map_err(io_error)?;
    input.read_exact(buf).map_err(|error| match error.kind() {
        io::ErrorKind::UnexpectedEof => damaged("the file ends too early"),
        _ => io_error(error),
    })
}

/// Copies the bytes `from..to` of `input` to `out`.
fn copy_range<R: Read + Seek>(
    input: &mut R,
    from: u64,
    to: u64,
    out: &mut impl Write,
) -> Result<(), ImportError> {
    input.seek(SeekFrom::Start(from)).map_err(io_error)?;
    let copied = io::copy(&mut input.by_ref().take(to - from), out).map_err(io_error)?;
    if copied != to - from {
        return Err(damaged("the file ends too early"));
    }
    Ok(())
}

/// Where the content starts after the ID3v2 tags at `pos`, if any (some
/// files carry several).
fn skip_id3v2<R: Read + Seek>(input: &mut R, mut pos: u64, len: u64) -> Result<u64, ImportError> {
    loop {
        let mut header = [0u8; 10];
        if len - pos < 10 {
            return Ok(pos);
        }
        read_at(input, pos, &mut header)?;
        if &header[..3] != b"ID3" {
            return Ok(pos);
        }
        let size = syncsafe(&header[6..10]).ok_or_else(|| damaged("a bad ID3v2 tag"))?;
        let footer = if header[5] & 0x10 != 0 { 10 } else { 0 };
        pos += 10 + size + footer;
        if pos > len {
            return Err(damaged("an ID3v2 tag longer than the file"));
        }
    }
}

/// Where the content ends before the tags appended to it (ID3v1, APE,
/// Lyrics3, an ID3v2 tag with a footer), in any order.
fn trailing_tags_start<R: Read + Seek>(
    input: &mut R,
    start: u64,
    mut end: u64,
) -> Result<u64, ImportError> {
    loop {
        let before = end;
        if end - start >= 128 {
            let mut tag = [0u8; 3];
            read_at(input, end - 128, &mut tag)?;
            if &tag == b"TAG" {
                end -= 128;
            }
        }
        if end - start >= 32 {
            let mut footer = [0u8; 32];
            read_at(input, end - 32, &mut footer)?;
            if &footer[..8] == b"APETAGEX" {
                let size = u64::from(u32::from_le_bytes(footer[12..16].try_into().unwrap()));
                let flags = u32::from_le_bytes(footer[20..24].try_into().unwrap());
                let header = if flags & (1 << 31) != 0 { 32 } else { 0 };
                end = end
                    .checked_sub(size + header)
                    .filter(|&end| end >= start)
                    .ok_or_else(|| damaged("an APE tag longer than the file"))?;
            }
        }
        if end - start >= 15 {
            let mut footer = [0u8; 15];
            read_at(input, end - 15, &mut footer)?;
            if &footer[6..] == b"LYRICS200" {
                let size = std::str::from_utf8(&footer[..6])
                    .ok()
                    .and_then(|size| size.parse::<u64>().ok())
                    .ok_or_else(|| damaged("a bad Lyrics3 tag"))?;
                end = end
                    .checked_sub(size + 15)
                    .filter(|&end| end >= start)
                    .ok_or_else(|| damaged("a Lyrics3 tag longer than the file"))?;
            }
        }
        if end - start >= 10 {
            let mut footer = [0u8; 10];
            read_at(input, end - 10, &mut footer)?;
            if &footer[..3] == b"3DI" {
                let size = syncsafe(&footer[6..10]).ok_or_else(|| damaged("a bad ID3v2 footer"))?;
                end = end
                    .checked_sub(size + 20)
                    .filter(|&end| end >= start)
                    .ok_or_else(|| damaged("an ID3v2 tag longer than the file"))?;
            }
        }
        if end == before {
            return Ok(end);
        }
    }
}

/// A 28-bit ID3 size, 7 bits per byte.
fn syncsafe(bytes: &[u8]) -> Option<u64> {
    bytes.iter().try_fold(0u64, |size, &byte| {
        (byte & 0x80 == 0).then_some((size << 7) | u64::from(byte))
    })
}

fn io_error(error: io::Error) -> ImportError {
    ImportError::Failed(format!("read or write failed: {error}"))
}

fn damaged(what: &str) -> ImportError {
    ImportError::Failed(format!("damaged file: {what}"))
}

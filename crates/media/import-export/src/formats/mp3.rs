//! MP3: a sequence of frames, with no container around them.
//!
//! The copy keeps the frames, from the first one (often a Xing/Info frame
//! carrying the LAME header, needed for gapless playback and seeking) to
//! the last; it drops the ID3v2 tags before them, any junk between the tags
//! and the first frame, and the tags after the last (ID3v1, APE, Lyrics3).

use std::io::{Read, Seek, Write};

use tape_core::import::ImportError;

use super::{copy_range, read_head, trailing_tags_start};

/// How far after the tags the first frame is looked for.
const SEARCH: u64 = 64 * 1024;
/// Frames in a row needed to believe it is MP3.
const CONFIRM: usize = 3;

/// Writes the copy and returns `true` if `input` is MP3 from `start`;
/// writes nothing and returns `false` if it is not.
pub(super) fn normalize<R: Read + Seek>(
    input: &mut R,
    start: u64,
    len: u64,
    out: &mut impl Write,
) -> Result<bool, ImportError> {
    let end = trailing_tags_start(input, start, len)?;
    let mut window = vec![0u8; (end - start).min(SEARCH + 4) as usize];
    let window = read_head(input, start, &mut window)?;
    let Some(first) = window
        .windows(4)
        .enumerate()
        .filter(|(_, header)| frame_length([header[0], header[1], header[2], header[3]]).is_some())
        .map(|(at, _)| at)
        .find(|&at| confirmed(input, start + at as u64, end))
    else {
        return Ok(false);
    };
    copy_range(input, start + first as u64, end, out)?;
    Ok(true)
}

/// Whether `CONFIRM` frames follow each other from `pos` (or fewer that
/// end exactly at `end`).
fn confirmed<R: Read + Seek>(input: &mut R, mut pos: u64, end: u64) -> bool {
    for _ in 0..CONFIRM {
        if pos == end {
            return true;
        }
        let mut header = [0u8; 4];
        match read_head(input, pos, &mut header) {
            Ok(bytes) if bytes.len() == 4 => {}
            _ => return false,
        }
        let Some(length) = frame_length(header) else {
            return false;
        };
        pos += length;
        if pos > end {
            return false;
        }
    }
    true
}

/// The length of the MPEG audio layer III frame starting with `header`, if
/// it is one.
fn frame_length(header: [u8; 4]) -> Option<u64> {
    if header[0] != 0xff || header[1] & 0xe0 != 0xe0 {
        return None;
    }
    let version = (header[1] >> 3) & 0b11; // 00: 2.5, 01: reserved, 10: 2, 11: 1
    let layer = (header[1] >> 1) & 0b11; // 01: layer III
    let bitrate_index = usize::from(header[2] >> 4);
    let rate_index = usize::from((header[2] >> 2) & 0b11);
    let padding = u64::from((header[2] >> 1) & 1);
    if version == 0b01
        || layer != 0b01
        || bitrate_index == 0
        || bitrate_index == 15
        || rate_index == 3
    {
        return None;
    }
    const MPEG1: [u64; 15] = [
        0, 32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320,
    ];
    const MPEG2: [u64; 15] = [0, 8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160];
    const RATES: [u64; 3] = [44100, 48000, 32000];
    let (bitrate, rate, factor) = match version {
        0b11 => (MPEG1[bitrate_index], RATES[rate_index], 144),
        0b10 => (MPEG2[bitrate_index], RATES[rate_index] / 2, 72),
        _ => (MPEG2[bitrate_index], RATES[rate_index] / 4, 72),
    };
    Some(factor * bitrate * 1000 / rate + padding)
}

//! FLAC: `fLaC`, metadata blocks, then audio frames.
//!
//! The copy keeps `STREAMINFO`, `SEEKTABLE` and `CUESHEET` in their order,
//! and the frames; it drops every other block (comments, pictures,
//! padding, application data) and whatever came before `fLaC` or after
//! the last frame (ID3, APE).

use std::io::{Read, Seek, Write};

use tape_core::import::ImportError;

use super::{copy_range, damaged, io_error, read_at, trailing_tags_start};

const STREAMINFO: u8 = 0;
const SEEKTABLE: u8 = 3;
const CUESHEET: u8 = 5;
const INVALID: u8 = 127;

pub(super) fn normalize<R: Read + Seek>(
    input: &mut R,
    start: u64,
    len: u64,
    out: &mut impl Write,
) -> Result<(), ImportError> {
    let mut pos = start + 4;
    let mut kept: Vec<(u8, Vec<u8>)> = Vec::new();
    loop {
        let mut header = [0u8; 4];
        read_at(input, pos, &mut header)?;
        let last = header[0] & 0x80 != 0;
        let kind = header[0] & 0x7f;
        let size = u64::from(u32::from_be_bytes([0, header[1], header[2], header[3]]));
        pos += 4;
        if kind == INVALID || pos + size > len {
            return Err(damaged("a bad FLAC metadata block"));
        }
        if kept.is_empty() && kind != STREAMINFO {
            return Err(damaged("FLAC without STREAMINFO first"));
        }
        if matches!(kind, STREAMINFO | SEEKTABLE | CUESHEET) {
            let mut body = vec![0u8; size as usize];
            read_at(input, pos, &mut body)?;
            kept.push((kind, body));
        }
        pos += size;
        if last {
            break;
        }
    }

    let end = trailing_tags_start(input, pos, len)?;
    let mut sync = [0u8; 2];
    if end - pos < 2 {
        return Err(damaged("FLAC without audio"));
    }
    read_at(input, pos, &mut sync)?;
    if sync[0] != 0xff || sync[1] & 0xfe != 0xf8 {
        return Err(damaged("FLAC audio does not start with a frame"));
    }

    out.write_all(b"fLaC").map_err(io_error)?;
    let count = kept.len();
    for (index, (kind, body)) in kept.iter().enumerate() {
        let last = if index + 1 == count { 0x80 } else { 0 };
        let size = (body.len() as u32).to_be_bytes();
        out.write_all(&[last | kind, size[1], size[2], size[3]])
            .map_err(io_error)?;
        out.write_all(body).map_err(io_error)?;
    }
    copy_range(input, pos, end, out)
}

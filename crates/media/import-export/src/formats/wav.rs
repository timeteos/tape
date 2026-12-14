//! WAV: a `RIFF` header, then chunks.
//!
//! The copy keeps the `fmt `, `fact` (compressed WAV) and `data` chunks, in
//! that order; it drops every other chunk (`LIST/INFO`, `id3 `, `bext`...).

use std::io::{Read, Seek, Write};

use tape_core::import::ImportError;

use super::{copy_range, damaged, io_error, read_at};

pub(super) fn normalize<R: Read + Seek>(
    input: &mut R,
    start: u64,
    len: u64,
    out: &mut impl Write,
) -> Result<(), ImportError> {
    let mut fmt = None;
    let mut fact = None;
    let mut data = None;
    let mut pos = start + 12;
    while len - pos >= 8 {
        let mut header = [0u8; 8];
        read_at(input, pos, &mut header)?;
        let size = u64::from(u32::from_le_bytes(header[4..8].try_into().unwrap()));
        let body = pos + 8;
        if body + size > len {
            return Err(damaged("a WAV chunk longer than the file"));
        }
        match &header[..4] {
            b"fmt " if fmt.is_none() => fmt = Some((body, size)),
            b"fact" if fact.is_none() => fact = Some((body, size)),
            b"data" if data.is_none() => data = Some((body, size)),
            _ => {}
        }
        // Chunks are aligned on two bytes; the padding byte of the last one
        // is often missing.
        pos = (body + size + (size & 1)).min(len);
    }
    let (Some(fmt), Some(data)) = (fmt, data) else {
        return Err(damaged("WAV without its fmt or data chunk"));
    };

    let chunks = [(b"fmt ", Some(fmt)), (b"fact", fact), (b"data", Some(data))];
    let riff_size: u64 = 4 + chunks
        .iter()
        .filter_map(|(_, chunk)| *chunk)
        .map(|(_, size)| 8 + size + (size & 1))
        .sum::<u64>();
    let riff_size = u32::try_from(riff_size)
        .map_err(|_| ImportError::Unsupported("WAV over 4 GB".to_owned()))?;
    out.write_all(b"RIFF").map_err(io_error)?;
    out.write_all(&riff_size.to_le_bytes()).map_err(io_error)?;
    out.write_all(b"WAVE").map_err(io_error)?;
    for (id, chunk) in chunks {
        let Some((body, size)) = chunk else { continue };
        out.write_all(id).map_err(io_error)?;
        out.write_all(&(size as u32).to_le_bytes())
            .map_err(io_error)?;
        copy_range(input, body, body + size, out)?;
        if size & 1 == 1 {
            out.write_all(&[0]).map_err(io_error)?;
        }
    }
    Ok(())
}

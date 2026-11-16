//! Ogg Vorbis and Ogg Opus: pages, each numbered and checksummed, carrying
//! packets. The first packets are the headers: identification, comments,
//! and for Vorbis the setup; then audio.
//!
//! The copy keeps the identification and setup headers and the audio pages
//! as they are; the comment header, which is mandatory, is kept but empty
//! (no vendor string, no comments, no pictures). The headers are paginated
//! again, so the audio pages are renumbered and their checksums computed
//! again. One logical stream only: a file holding several (chained or
//! multiplexed) is refused.

use std::io::{BufReader, Read, Seek, SeekFrom, Write};

use tape_core::import::ImportError;

use super::{Format, damaged, io_error};

const CONTINUED: u8 = 0x01;
const FIRST: u8 = 0x02;
const LAST: u8 = 0x04;
/// The granule position of a page where no packet ends.
const NO_GRANULE: u64 = u64::MAX;

pub(super) fn normalize<R: Read + Seek>(
    input: &mut R,
    start: u64,
    len: u64,
    out: &mut impl Write,
) -> Result<Format, ImportError> {
    input.seek(SeekFrom::Start(start)).map_err(io_error)?;
    let mut pages = Pages {
        input: BufReader::with_capacity(256 * 1024, input.by_ref().take(len - start)),
    };

    // The headers: whole packets, gathered from as many pages as they take.
    let first = pages.next()?.ok_or_else(|| damaged("an empty Ogg file"))?;
    if first.flags & FIRST == 0 || first.flags & CONTINUED != 0 {
        return Err(damaged("an Ogg file that does not start with a stream"));
    }
    let serial = first.serial;
    let mut packets: Vec<Vec<u8>> = Vec::new();
    let mut partial: Vec<u8> = Vec::new();
    let mut format = None;
    let mut page = Some(first);
    let mut needed = usize::MAX;
    while packets.len() < needed {
        let current = match page.take() {
            Some(page) => page,
            None => pages
                .next()?
                .ok_or_else(|| damaged("Ogg headers cut short"))?,
        };
        if current.serial != serial || (current.flags & FIRST != 0 && !packets.is_empty()) {
            return Err(several_streams());
        }
        let mut offset = 0;
        for (index, &lace) in current.lacing.iter().enumerate() {
            partial.extend_from_slice(&current.body[offset..offset + usize::from(lace)]);
            offset += usize::from(lace);
            if lace < 255 {
                packets.push(std::mem::take(&mut partial));
                if packets.len() == 1 {
                    let (found, count) = identify(&packets[0])?;
                    format = Some(found);
                    needed = count;
                }
                if packets.len() == needed && index + 1 != current.lacing.len() {
                    return Err(damaged("Ogg audio that starts on a header page"));
                }
            }
        }
    }
    let format = format.expect("the first packet was identified");
    let comment = &packets[1];
    let expected: &[u8] = match format {
        Format::Vorbis => b"\x03vorbis",
        _ => b"OpusTags",
    };
    if !comment.starts_with(expected) {
        return Err(damaged("an Ogg comment header missing"));
    }

    // The headers, paginated again: the identification alone on the first
    // page, then the empty comment header (and the setup) from a new page.
    let mut sequence = 0;
    write_page(out, FIRST, 0, serial, &mut sequence, &[&packets[0]])?;
    let empty = match format {
        Format::Vorbis => b"\x03vorbis\0\0\0\0\0\0\0\0\x01".to_vec(),
        _ => b"OpusTags\0\0\0\0\0\0\0\0".to_vec(),
    };
    let rest: Vec<&[u8]> = std::iter::once(empty.as_slice())
        .chain(packets[2..].iter().map(Vec::as_slice))
        .collect();
    write_page(out, 0, 0, serial, &mut sequence, &rest)?;

    // The audio pages, as they are, renumbered.
    let mut ended = false;
    while let Some(page) = pages.next()? {
        if ended || page.serial != serial || page.flags & FIRST != 0 {
            return Err(several_streams());
        }
        ended = page.flags & LAST != 0;
        let mut header = page.header;
        header[18..22].copy_from_slice(&sequence.to_le_bytes());
        sequence += 1;
        emit(out, header, &page.lacing, &page.body)?;
    }
    Ok(format)
}

#[cfg(test)]
impl Page {
    pub(super) fn sequence(&self) -> u32 {
        u32::from_le_bytes(self.header[18..22].try_into().unwrap())
    }
}

/// The format and number of header packets from the first packet.
fn identify(packet: &[u8]) -> Result<(Format, usize), ImportError> {
    if packet.starts_with(b"\x01vorbis") {
        Ok((Format::Vorbis, 3))
    } else if packet.starts_with(b"OpusHead") {
        Ok((Format::Opus, 2))
    } else {
        Err(ImportError::Unsupported(
            "an Ogg file that is neither Vorbis nor Opus".to_owned(),
        ))
    }
}

fn several_streams() -> ImportError {
    ImportError::Unsupported("an Ogg file with several streams".to_owned())
}

pub(super) struct Page {
    /// The 27 bytes of its header, as read.
    header: [u8; 27],
    flags: u8,
    serial: u32,
    lacing: Vec<u8>,
    body: Vec<u8>,
}

pub(super) struct Pages<R> {
    input: BufReader<R>,
}

/// The pages of `input`, from its start.
#[cfg(test)]
pub(super) fn pages<R: Read>(input: R) -> Pages<R> {
    Pages {
        input: BufReader::new(input),
    }
}

impl<R: Read> Pages<R> {
    /// The next page, checked; `None` at the end of the file.
    pub(super) fn next(&mut self) -> Result<Option<Page>, ImportError> {
        let mut header = [0u8; 27];
        match self.input.read(&mut header[..1]).map_err(io_error)? {
            0 => return Ok(None),
            _ => self.read(&mut header[1..])?,
        }
        if &header[..4] != b"OggS" || header[4] != 0 {
            return Err(damaged("a bad Ogg page"));
        }
        let mut lacing = vec![0u8; usize::from(header[26])];
        self.read(&mut lacing)?;
        let mut body = vec![0u8; lacing.iter().map(|&lace| usize::from(lace)).sum()];
        self.read(&mut body)?;
        let stored = u32::from_le_bytes(header[22..26].try_into().unwrap());
        let mut zeroed = header;
        zeroed[22..26].fill(0);
        if crc(&[&zeroed, &lacing, &body]) != stored {
            return Err(damaged("an Ogg page with a bad checksum"));
        }
        Ok(Some(Page {
            flags: header[5],
            serial: u32::from_le_bytes(header[14..18].try_into().unwrap()),
            header,
            lacing,
            body,
        }))
    }

    fn read(&mut self, buf: &mut [u8]) -> Result<(), ImportError> {
        self.input
            .read_exact(buf)
            .map_err(|error| match error.kind() {
                std::io::ErrorKind::UnexpectedEof => damaged("an Ogg page cut short"),
                _ => io_error(error),
            })
    }
}

/// Writes `packets` on as many pages as they take, from a new page, with
/// `flags` on the first one. A page where a packet ends gets `granule`, one
/// where none does gets [`NO_GRANULE`].
fn write_page(
    out: &mut impl Write,
    flags: u8,
    granule: u64,
    serial: u32,
    sequence: &mut u32,
    packets: &[&[u8]],
) -> Result<(), ImportError> {
    // Each packet is laced as 255-byte segments and a last shorter one
    // (maybe empty).
    let mut segments: Vec<(u8, bool)> = Vec::new();
    let mut data: Vec<u8> = Vec::new();
    for packet in packets {
        let full = packet.len() / 255;
        segments.extend(std::iter::repeat_n((255, false), full));
        segments.push(((packet.len() % 255) as u8, true));
        data.extend_from_slice(packet);
    }
    let mut offset = 0;
    let mut continued = false;
    for page in segments.chunks(255) {
        let lacing: Vec<u8> = page.iter().map(|(lace, _)| *lace).collect();
        let size: usize = lacing.iter().map(|&lace| usize::from(lace)).sum();
        let ends = page.iter().any(|(_, last)| *last);
        let mut header = [0u8; 27];
        header[..4].copy_from_slice(b"OggS");
        header[5] = if continued { CONTINUED } else { 0 } | if offset == 0 { flags } else { 0 };
        let granule = if ends { granule } else { NO_GRANULE };
        header[6..14].copy_from_slice(&granule.to_le_bytes());
        header[14..18].copy_from_slice(&serial.to_le_bytes());
        header[18..22].copy_from_slice(&sequence.to_le_bytes());
        *sequence += 1;
        emit(out, header, &lacing, &data[offset..offset + size])?;
        offset += size;
        continued = !page.last().is_some_and(|(_, last)| *last);
    }
    Ok(())
}

/// Writes a page: `header` with its segment count and checksum filled in.
fn emit(
    out: &mut impl Write,
    mut header: [u8; 27],
    lacing: &[u8],
    body: &[u8],
) -> Result<(), ImportError> {
    header[26] = lacing.len() as u8;
    header[22..26].fill(0);
    let checksum = crc(&[&header, lacing, body]);
    header[22..26].copy_from_slice(&checksum.to_le_bytes());
    out.write_all(&header).map_err(io_error)?;
    out.write_all(lacing).map_err(io_error)?;
    out.write_all(body).map_err(io_error)
}

/// The Ogg checksum: CRC-32, polynomial 0x04c11db7, no reflection, starting
/// from zero.
fn crc(parts: &[&[u8]]) -> u32 {
    static TABLE: std::sync::OnceLock<[u32; 256]> = std::sync::OnceLock::new();
    let table = TABLE.get_or_init(|| {
        let mut table = [0u32; 256];
        for (index, entry) in table.iter_mut().enumerate() {
            let mut value = (index as u32) << 24;
            for _ in 0..8 {
                value = if value & 0x8000_0000 != 0 {
                    (value << 1) ^ 0x04c1_1db7
                } else {
                    value << 1
                };
            }
            *entry = value;
        }
        table
    });
    let mut value = 0u32;
    for part in parts {
        for &byte in *part {
            value = (value << 8) ^ table[((value >> 24) as u8 ^ byte) as usize];
        }
    }
    value
}

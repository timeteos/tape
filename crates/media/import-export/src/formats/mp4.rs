//! MP4 (M4A: AAC, ALAC): nested boxes. `ftyp` names the file type, `moov`
//! is the index (tracks, codecs, where each chunk of audio is), `mdat` the
//! audio.
//!
//! The copy is always `ftyp`, `moov`, `mdat`, whatever the order of the
//! source. Its `moov` drops every `udta` (where iTunes tags live, in
//! `udta/meta/ilst`), `meta`, `free`, `skip` and `wide` box, and keeps the
//! rest. The index gives chunks as absolute positions in the file
//! (`stco`, `co64`): moving `mdat` shifts them all by the same amount.

use std::io::{Read, Seek, Write};

use tape_core::import::ImportError;

use super::{copy_range, damaged, io_error, read_at};

/// A `moov` larger than this is not read (a few MB for hours of audio).
const MAX_MOOV: u64 = 64 * 1024 * 1024;
/// An `ftyp` larger than this is not one (a few dozen bytes in practice).
const MAX_FTYP: u64 = 4096;

/// The boxes the copy looks into, each where it belongs: the path to the
/// chunk tables (`moov/trak/mdia/minf/stbl`) and to the handlers. A box
/// elsewhere is copied as it is. This also bounds the depth of the
/// rewriting, whatever the file nests.
const CONTAINERS: &[(&[u8; 4], &[u8; 4])] = &[
    (b"moov", b"trak"),
    (b"trak", b"mdia"),
    (b"trak", b"edts"),
    (b"mdia", b"minf"),
    (b"minf", b"stbl"),
    (b"minf", b"dinf"),
];

pub(super) fn normalize<R: Read + Seek>(
    input: &mut R,
    len: u64,
    out: &mut impl Write,
) -> Result<(), ImportError> {
    let mut ftyp = None;
    let mut moov = None;
    let mut mdat = None;
    let mut pos = 0;
    while len - pos >= 8 {
        let top = read_header(input, pos, len)?;
        match &top.kind {
            b"ftyp" | b"moov" | b"mdat" => {
                let slot = match &top.kind {
                    b"ftyp" => &mut ftyp,
                    b"moov" => &mut moov,
                    _ => &mut mdat,
                };
                if slot.replace(top).is_some() {
                    return Err(ImportError::Unsupported(format!(
                        "an MP4 file with several {} boxes",
                        String::from_utf8_lossy(&top.kind)
                    )));
                }
            }
            b"moof" | b"mfra" | b"sidx" | b"styp" => {
                return Err(ImportError::Unsupported("a fragmented MP4 file".to_owned()));
            }
            _ => {}
        }
        pos = top.end;
    }
    let (Some(ftyp), Some(moov), Some(mdat)) = (ftyp, moov, mdat) else {
        return Err(damaged("MP4 without its ftyp, moov or mdat box"));
    };
    if moov.end - moov.start > MAX_MOOV {
        return Err(ImportError::Unsupported(
            "an MP4 index over 64 MB".to_owned(),
        ));
    }
    if ftyp.end - ftyp.start > MAX_FTYP {
        return Err(damaged("an MP4 ftyp box too large"));
    }

    let mut ftyp_bytes = vec![0u8; (ftyp.end - ftyp.start) as usize];
    read_at(input, ftyp.start, &mut ftyp_bytes)?;
    let mut moov_body = vec![0u8; (moov.end - moov.body) as usize];
    read_at(input, moov.body, &mut moov_body)?;

    let audio = (mdat.body, mdat.end);
    let audio_len = mdat.end - mdat.body;
    let mdat_header = if audio_len + 8 > u64::from(u32::MAX) {
        16
    } else {
        8
    };

    // The size of the new index does not depend on the shift: build it once
    // to know where the audio lands, then with the shift.
    let mut index = Index::default();
    let unshifted = write_box(
        *b"moov",
        &rewrite(*b"moov", &moov_body, 0, audio, &mut index)?,
    );
    index.check()?;
    let new_audio_start = (ftyp_bytes.len() + unshifted.len()) as u64 + mdat_header;
    let shift = new_audio_start as i64 - mdat.body as i64;
    let moov_bytes = write_box(
        *b"moov",
        &rewrite(*b"moov", &moov_body, shift, audio, &mut Index::default())?,
    );

    out.write_all(&ftyp_bytes).map_err(io_error)?;
    out.write_all(&moov_bytes).map_err(io_error)?;
    if mdat_header == 16 {
        out.write_all(&1u32.to_be_bytes()).map_err(io_error)?;
        out.write_all(b"mdat").map_err(io_error)?;
        out.write_all(&(audio_len + 16).to_be_bytes())
            .map_err(io_error)?;
    } else {
        out.write_all(&((audio_len + 8) as u32).to_be_bytes())
            .map_err(io_error)?;
        out.write_all(b"mdat").map_err(io_error)?;
    }
    copy_range(input, mdat.body, mdat.end, out)
}

/// A box of the file: its type, where it starts, where its content starts
/// (after the header), where it ends.
#[derive(Debug, Clone, Copy)]
struct Header {
    kind: [u8; 4],
    start: u64,
    body: u64,
    end: u64,
}

fn read_header<R: Read + Seek>(input: &mut R, pos: u64, len: u64) -> Result<Header, ImportError> {
    let mut bytes = [0u8; 8];
    read_at(input, pos, &mut bytes)?;
    let size = u64::from(u32::from_be_bytes(bytes[..4].try_into().unwrap()));
    let kind: [u8; 4] = bytes[4..8].try_into().unwrap();
    let (size, header) = match size {
        0 => (len - pos, 8),
        1 => {
            let mut large = [0u8; 8];
            read_at(input, pos + 8, &mut large)?;
            (u64::from_be_bytes(large), 16)
        }
        size => (size, 8),
    };
    if size < header || pos + size > len {
        return Err(damaged("a bad MP4 box"));
    }
    Ok(Header {
        kind,
        start: pos,
        body: pos + header,
        end: pos + size,
    })
}

/// What the index says about the tracks, to refuse what is not audio.
#[derive(Default)]
struct Index {
    handlers: Vec<[u8; 4]>,
    sample_entries: Vec<[u8; 4]>,
}

impl Index {
    fn check(&self) -> Result<(), ImportError> {
        if self.handlers.contains(b"vide") {
            return Err(ImportError::Unsupported(
                "an MP4 file with video".to_owned(),
            ));
        }
        if !self.handlers.contains(b"soun") {
            return Err(damaged("MP4 without an audio track"));
        }
        if self
            .sample_entries
            .iter()
            .any(|entry| matches!(entry, b"enca" | b"drms" | b"encv"))
        {
            return Err(ImportError::Unsupported(
                "a protected (DRM) MP4 file".to_owned(),
            ));
        }
        if self.sample_entries.contains(b"Opus") {
            return Err(ImportError::Unsupported("Opus".to_owned()));
        }
        Ok(())
    }
}

/// The content of the container box `parent`, rewritten: the boxes
/// dropped, the chunk positions shifted by `shift`. `audio` is where the
/// audio was.
fn rewrite(
    parent: [u8; 4],
    body: &[u8],
    shift: i64,
    audio: (u64, u64),
    index: &mut Index,
) -> Result<Vec<u8>, ImportError> {
    let mut out = Vec::with_capacity(body.len());
    let mut pos = 0;
    while body.len() - pos >= 8 {
        let size = u32::from_be_bytes(body[pos..pos + 4].try_into().unwrap()) as usize;
        let kind: [u8; 4] = body[pos + 4..pos + 8].try_into().unwrap();
        let (size, header) = match size {
            0 => (body.len() - pos, 8),
            1 if body.len() - pos >= 16 => (
                usize::try_from(u64::from_be_bytes(
                    body[pos + 8..pos + 16].try_into().unwrap(),
                ))
                .map_err(|_| damaged("a bad MP4 box"))?,
                16,
            ),
            1 => return Err(damaged("a bad MP4 box")),
            size => (size, 8),
        };
        if size < header || size > body.len() - pos {
            return Err(damaged("a bad MP4 box"));
        }
        let child = &body[pos + header..pos + size];
        let contained = CONTAINERS
            .iter()
            .any(|(outer, inner)| **outer == parent && **inner == kind);
        match &kind {
            b"udta" | b"meta" | b"free" | b"skip" | b"wide" => {}
            _ if contained => {
                out.extend(write_box(kind, &rewrite(kind, child, shift, audio, index)?));
            }
            b"stco" if &parent == b"stbl" => {
                out.extend(write_box(kind, &shift_offsets::<4>(child, shift, audio)?))
            }
            b"co64" if &parent == b"stbl" => {
                out.extend(write_box(kind, &shift_offsets::<8>(child, shift, audio)?))
            }
            _ => {
                if &kind == b"hdlr" && &parent == b"mdia" && child.len() >= 12 {
                    index.handlers.push(child[8..12].try_into().unwrap());
                }
                if &kind == b"stsd" && &parent == b"stbl" && child.len() >= 16 {
                    index.sample_entries.push(child[12..16].try_into().unwrap());
                }
                out.extend_from_slice(&body[pos..pos + size]);
            }
        }
        pos += size;
    }
    Ok(out)
}

/// An `stco` (`N` = 4) or `co64` (`N` = 8) body with every chunk position
/// shifted. Every position must be in the audio.
fn shift_offsets<const N: usize>(
    body: &[u8],
    shift: i64,
    audio: (u64, u64),
) -> Result<Vec<u8>, ImportError> {
    if body.len() < 8 {
        return Err(damaged("a bad MP4 chunk table"));
    }
    let count = u32::from_be_bytes(body[4..8].try_into().unwrap()) as usize;
    if body.len() != 8 + count * N {
        return Err(damaged("a bad MP4 chunk table"));
    }
    let mut out = body[..8].to_vec();
    for entry in body[8..].as_chunks::<N>().0 {
        let entry = entry.as_slice();
        let offset = if N == 4 {
            u64::from(u32::from_be_bytes(entry.try_into().unwrap()))
        } else {
            u64::from_be_bytes(entry.try_into().unwrap())
        };
        if offset < audio.0 || offset >= audio.1 {
            return Err(ImportError::Unsupported(
                "an MP4 file with audio outside its mdat box".to_owned(),
            ));
        }
        let shifted = offset
            .checked_add_signed(shift)
            .ok_or_else(|| damaged("a bad MP4 chunk table"))?;
        if N == 4 {
            let shifted = u32::try_from(shifted)
                .map_err(|_| ImportError::Unsupported("an MP4 file over 4 GB".to_owned()))?;
            out.extend_from_slice(&shifted.to_be_bytes());
        } else {
            out.extend_from_slice(&shifted.to_be_bytes());
        }
    }
    Ok(out)
}

/// A box around `body`.
fn write_box(kind: [u8; 4], body: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(body.len() + 16);
    match u32::try_from(body.len() + 8) {
        Ok(size) => {
            out.extend_from_slice(&size.to_be_bytes());
            out.extend_from_slice(&kind);
        }
        Err(_) => {
            out.extend_from_slice(&1u32.to_be_bytes());
            out.extend_from_slice(&kind);
            out.extend_from_slice(&(body.len() as u64 + 16).to_be_bytes());
        }
    }
    out.extend_from_slice(body);
    out
}

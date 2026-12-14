//! Integrated loudness of an audio file (ADR 0007): EBU R128 / ITU BS.1770,
//! from the audio decoded with symphonia. Only the background measuring uses
//! it; an import reads the tags.

use std::io;
use std::path::Path;

use ebur128::{EbuR128, Mode};
use tape_core::Loudness;

use crate::decode::decode;

/// The integrated loudness of the audio file at `path`. `Err` if the file
/// cannot be opened or read (it may be there later: no verdict). `Ok(None)`
/// if it has none: it cannot be decoded (a damaged file), is silent, or its
/// loudness is not plausible.
pub fn measure(path: &Path) -> io::Result<Option<Loudness>> {
    let mut meter = None::<EbuR128>;
    let decoded = decode(path, |spec, planes| {
        let meter = match &mut meter {
            Some(meter) => meter,
            None => match EbuR128::new(spec.channels as u32, spec.rate, Mode::I) {
                Ok(created) => meter.insert(created),
                Err(_) => return false,
            },
        };
        meter.add_frames_planar_f32(planes).is_ok()
    })?;
    if !decoded {
        return Ok(None);
    }
    Ok(meter
        .and_then(|meter| meter.loudness_global().ok())
        .and_then(Loudness::from_lufs))
}

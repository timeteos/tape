//! Integrated loudness of an audio file (ADR 0007): EBU R128 / ITU BS.1770,
//! from the audio decoded with symphonia. Only the background measuring uses
//! it; an import reads the tags.

use std::fs::File;
use std::io;
use std::path::Path;

use ebur128::{EbuR128, Mode};
use symphonia::core::codecs::audio::AudioDecoderOptions;
use symphonia::core::errors::Error;
use symphonia::core::formats::{FormatOptions, TrackType, probe::Hint};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use tape_core::Loudness;

/// The integrated loudness of the audio file at `path`. `Err` if the file
/// cannot be opened or read (it may be there later: no verdict). `Ok(None)`
/// if it has none: it cannot be decoded (a damaged file), is silent, or its
/// loudness is not plausible.
/// Symphonia can panic on malformed audio: that is `Ok(None)` too.
pub fn measure(path: &Path) -> io::Result<Option<Loudness>> {
    std::panic::catch_unwind(|| decode_and_measure(path)).unwrap_or(Ok(None))
}

/// What a symphonia error says of the file: a read that failed is no verdict
/// (`Err`), unlike a file that ends too soon or is not audio (`Ok(None)`).
fn failed(error: Error) -> io::Result<Option<Loudness>> {
    match error {
        Error::IoError(error) if error.kind() != io::ErrorKind::UnexpectedEof => Err(error),
        _ => Ok(None),
    }
}

fn decode_and_measure(path: &Path) -> io::Result<Option<Loudness>> {
    let stream = MediaSourceStream::new(Box::new(File::open(path)?), Default::default());
    let mut format = match symphonia::default::get_probe().probe(
        &Hint::new(),
        stream,
        FormatOptions::default(),
        MetadataOptions::default(),
    ) {
        Ok(format) => format,
        Err(error) => return failed(error),
    };
    let Some(track) = format.default_track(TrackType::Audio) else {
        return Ok(None);
    };
    let id = track.id;
    let Some(params) = track
        .codec_params
        .as_ref()
        .and_then(|params| params.audio())
    else {
        return Ok(None);
    };
    let Ok(mut decoder) = symphonia::default::get_codecs()
        .make_audio_decoder(params, &AudioDecoderOptions::default())
    else {
        return Ok(None);
    };
    let mut meter = None::<EbuR128>;
    let mut planes = Vec::<Vec<f32>>::new();
    loop {
        let packet = match format.next_packet() {
            Ok(Some(packet)) => packet,
            Ok(None) => break,
            Err(error) => return failed(error),
        };
        if packet.track_id != id {
            continue;
        }
        let Ok(decoded) = decoder.decode(&packet) else {
            return Ok(None);
        };
        let spec = decoded.spec();
        let meter = match &mut meter {
            // A stream changing its format midway is not measured.
            Some(meter)
                if meter.channels() as usize != spec.channels().count()
                    || meter.rate() != spec.rate() =>
            {
                return Ok(None);
            }
            Some(meter) => meter,
            None => {
                let Ok(created) =
                    EbuR128::new(spec.channels().count() as u32, spec.rate(), Mode::I)
                else {
                    return Ok(None);
                };
                meter.insert(created)
            }
        };
        decoded.copy_to_vecs_planar(&mut planes);
        let planes: Vec<&[f32]> = planes.iter().map(Vec::as_slice).collect();
        if meter.add_frames_planar_f32(&planes).is_err() {
            return Ok(None);
        }
    }
    Ok(meter
        .and_then(|meter| meter.loudness_global().ok())
        .and_then(Loudness::from_lufs))
}

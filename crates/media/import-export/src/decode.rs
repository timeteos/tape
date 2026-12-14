//! Decoding a whole audio file with symphonia, for what is measured from
//! its samples: its loudness, its waveform.

use std::fs::File;
use std::io;
use std::path::Path;

use symphonia::core::codecs::audio::AudioDecoderOptions;
use symphonia::core::errors::Error;
use symphonia::core::formats::{FormatOptions, TrackType, probe::Hint};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;

/// What every block of a stream has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Spec {
    pub(crate) channels: usize,
    pub(crate) rate: u32,
}

/// Decodes the audio file at `path` from start to end, giving `block` each
/// block of its samples, one plane per channel. `Err` if the file cannot be
/// opened or read (it may be there later: no verdict). `Ok(false)` if it
/// cannot be decoded (a damaged file, not audio, a stream changing its
/// format midway), or `block` refused a block by returning `false`.
/// Symphonia can panic on malformed audio: that is `Ok(false)` too.
pub(crate) fn decode(path: &Path, block: impl FnMut(Spec, &[&[f32]]) -> bool) -> io::Result<bool> {
    let mut block = block;
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        decode_unguarded(path, &mut block)
    }))
    .unwrap_or(Ok(false))
}

/// What a symphonia error says of the file: a read that failed is no verdict
/// (`Err`), unlike a file that ends too soon or is not audio (`Ok(false)`).
fn failed(error: Error) -> io::Result<bool> {
    match error {
        Error::IoError(error) if error.kind() != io::ErrorKind::UnexpectedEof => Err(error),
        _ => Ok(false),
    }
}

fn decode_unguarded(
    path: &Path,
    block: &mut dyn FnMut(Spec, &[&[f32]]) -> bool,
) -> io::Result<bool> {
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
        return Ok(false);
    };
    let id = track.id;
    let Some(params) = track
        .codec_params
        .as_ref()
        .and_then(|params| params.audio())
    else {
        return Ok(false);
    };
    let Ok(mut decoder) = symphonia::default::get_codecs()
        .make_audio_decoder(params, &AudioDecoderOptions::default())
    else {
        return Ok(false);
    };
    let mut first = None::<Spec>;
    let mut planes = Vec::<Vec<f32>>::new();
    loop {
        let packet = match format.next_packet() {
            Ok(Some(packet)) => packet,
            Ok(None) => return Ok(true),
            Err(error) => return failed(error),
        };
        if packet.track_id != id {
            continue;
        }
        let Ok(decoded) = decoder.decode(&packet) else {
            return Ok(false);
        };
        let spec = Spec {
            channels: decoded.spec().channels().count(),
            rate: decoded.spec().rate(),
        };
        if *first.get_or_insert(spec) != spec {
            return Ok(false);
        }
        decoded.copy_to_vecs_planar(&mut planes);
        let planes: Vec<&[f32]> = planes.iter().map(Vec::as_slice).collect();
        if !block(spec, &planes) {
            return Ok(false);
        }
    }
}

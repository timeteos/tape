//! Importing files (ADR 0006): finding the files of a folder that may be
//! audio, and making of each a normalized copy (its audio, without its
//! metadata), its cover, and the fields of its track. And, to export the
//! library, a tagged copy of a stored file.
//!
//! Desktop and mobile both use `FileImporter`. No database or network access.

mod decode;
mod export;
mod formats;
mod list;
mod loudness;
mod playlists;
mod prepare;
mod tags;
mod waveform;

pub use export::{export, export_track};
pub use formats::Format;
pub(crate) use list::list;
pub use loudness::measure;
pub use playlists::{read_playlist, scan};
pub use prepare::prepare;
pub use waveform::waveform;

/// Read technical properties by probing the contents, including extensionless blobs.
pub fn audio_properties(path: &std::path::Path) -> Option<tape_core::import::AudioProperties> {
    use lofty::config::ParseOptions;
    use lofty::file::FileType;
    use lofty::mp4::{Mp4Codec, Mp4File};
    use lofty::prelude::{AudioFile, TaggedFileExt};
    use lofty::properties::FileProperties;

    let probe = lofty::probe::Probe::open(path)
        .ok()?
        .guess_file_type()
        .ok()?;
    let (codec, properties) = if probe.file_type()? == FileType::Mp4 {
        // Only the format's own properties say which codec the MP4 holds.
        let file = Mp4File::read_from(&mut probe.into_inner(), ParseOptions::new()).ok()?;
        let properties = file.properties().clone();
        let codec = match properties.codec() {
            Some(Mp4Codec::AAC) => Some("AAC"),
            Some(Mp4Codec::ALAC) => Some("ALAC"),
            Some(Mp4Codec::MP3) => Some("MP3"),
            Some(Mp4Codec::FLAC) => Some("FLAC"),
            _ => None,
        };
        (codec, FileProperties::from(properties))
    } else {
        let file = probe.read().ok()?;
        let codec = match file.file_type() {
            FileType::Flac => Some("FLAC"),
            FileType::Mpeg => Some("MP3"),
            // The only codec of a WAV that Tape decodes.
            FileType::Wav => Some("PCM"),
            _ => None,
        };
        (codec, file.properties().clone())
    };
    Some(tape_core::import::AudioProperties {
        codec,
        bitrate_kbps: properties.audio_bitrate().filter(|value| *value > 0),
        sample_rate_hz: properties.sample_rate().filter(|value| *value > 0),
    })
}

mod importer;
pub use importer::FileImporter;

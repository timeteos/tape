//! Importing files (ADR 0006): finding the files of a folder that may be
//! audio, and making of each a normalized copy (its audio, without its
//! metadata), its cover, and the fields of its track. And, to export the
//! library, a tagged copy of a stored file.
//!
//! Desktop only: the desktop app adapts these functions to the app's
//! `Importer` trait. Nothing here touches a database or the network.

mod decode;
mod export;
mod formats;
mod list;
mod loudness;
mod playlists;
mod prepare;
mod tags;
mod waveform;

pub use export::export;
pub use formats::Format;
pub(crate) use list::list;
pub use loudness::measure;
pub use playlists::{read_playlist, scan};
pub use prepare::prepare;
pub use waveform::waveform;

/// Read technical properties by probing the contents, including extensionless blobs.
pub fn audio_properties(path: &std::path::Path) -> Option<tape_core::import::AudioProperties> {
    use lofty::prelude::{AudioFile, TaggedFileExt};
    let file = lofty::probe::Probe::open(path)
        .ok()?
        .guess_file_type()
        .ok()?
        .read()
        .ok()?;
    let properties = file.properties();
    Some(tape_core::import::AudioProperties {
        file_type: match file.file_type() {
            lofty::file::FileType::Mpeg => "MP3".to_owned(),
            lofty::file::FileType::Mp4 => "MP4".to_owned(),
            other => format!("{other:?}").to_uppercase(),
        },
        bitrate_kbps: properties.audio_bitrate().filter(|value| *value > 0),
        sample_rate_hz: properties.sample_rate().filter(|value| *value > 0),
    })
}

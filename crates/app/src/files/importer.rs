//! The importer a device may have (ADR 0006, sections 2 and 3). The
//! desktop app gives one, built on `tape-import-export`; mobile gives none, and
//! the app then cannot import.

use std::path::{Path, PathBuf};

pub use tape_core::import::{
    ExportArtist, ExportLayout, ExportPhase, ExportPlaylist, ExportProgress, ExportReport,
    ExportTags, ExportTrack, ImportError, ImportPlan, Playlist, Prepared, PreparedFile, Source,
};

/// Turns a user's file into a normalized copy and the fields of its track.
/// Touches no database and no network.
///
/// Both calls are slow (disk, CPU) and blocking: the app makes them on
/// threads of its own, one file per `prepare`.
pub trait Importer: Send + Sync {
    /// Find audio and local playlists across one or more paths.
    fn scan(&self, roots: &[PathBuf]) -> Result<ImportPlan, ImportError>;

    /// Read technical audio properties. Called on a blocking worker.
    fn audio_properties(&self, _path: &Path) -> Option<tape_core::import::AudioProperties> {
        None
    }

    /// Export a catalog snapshot into a folder. Blocking; never replaces files.
    fn export(
        &self,
        folder: &Path,
        tracks: Vec<ExportTrack>,
        playlists: Vec<ExportPlaylist>,
        artists: Vec<ExportArtist>,
        layout: ExportLayout,
        progress: &dyn Fn(ExportProgress),
    ) -> Result<ExportReport, ImportError>;

    /// Reads `source` without changing it, and writes its normalized copy,
    /// and its cover if any, into `scratch`.
    fn prepare(&self, source: &Source, scratch: &Path) -> Result<Prepared, ImportError>;

    /// The loudness of the audio file at `path`: `Ok(None)` if it has none
    /// (not decodable, silent), `Err` if the file could not be read (no
    /// verdict). Blocking, and slow: a whole decode.
    fn measure_loudness(&self, path: &Path) -> std::io::Result<Option<tape_core::Loudness>>;

    /// How loud the audio file at `path` is along its length: `bars` values
    /// from its start to its end, 255 for its loudest. `Ok(None)` if it
    /// cannot be decoded, `Err` if the file could not be read. Blocking, and
    /// slow: a whole decode.
    fn waveform(&self, path: &Path, bars: usize) -> std::io::Result<Option<Vec<u8>>>;
}

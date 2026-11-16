//! The importer a device may have (ADR 0006, sections 2 and 3). The
//! desktop app gives one, built on `tape-import-export`; mobile gives none, and
//! the app then cannot import.

use std::path::Path;

pub use tape_core::import::{
    ExportPhase, ExportPlaylist, ExportProgress, ExportReport, ExportTags, ExportTrack,
    ImportError, ImportPlan, Playlist, Prepared, PreparedFile, Source,
};

/// Turns a user's file into a normalized copy and the fields of its track.
/// Touches no database and no network.
///
/// Both calls are slow (disk, CPU) and blocking: the app makes them on
/// threads of its own, one file per `prepare`.
pub trait Importer: Send + Sync {
    /// Find audio and local playlists.
    fn scan(&self, root: &Path) -> Result<ImportPlan, ImportError>;

    /// Read technical audio properties. Called on a blocking worker.
    fn audio_properties(&self, _path: &Path) -> Option<tape_core::import::AudioProperties> {
        None
    }

    /// Validate a user-selected image and write a content-addressed scratch copy.
    fn prepare_image(&self, _path: &Path, _scratch: &Path) -> Result<PreparedFile, ImportError> {
        Err(ImportError::Failed("Artwork editing is unavailable".into()))
    }

    /// Export a catalog snapshot into a folder. Blocking; never replaces files.
    fn export(
        &self,
        _folder: &Path,
        _tracks: Vec<ExportTrack>,
        _playlists: Vec<ExportPlaylist>,
        _progress: &dyn Fn(ExportProgress),
    ) -> Result<ExportReport, ImportError> {
        Err(ImportError::Unsupported("exporting".into()))
    }

    /// Reads `source` without changing it, and writes its normalized copy,
    /// and its cover if any, into `scratch`.
    fn prepare(&self, source: &Source, scratch: &Path) -> Result<Prepared, ImportError>;
}

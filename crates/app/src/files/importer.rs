//! The importer a device may have (ADR 0006, sections 2 and 3). The
//! desktop app gives one, built on `tape-import-export`; mobile gives none, and
//! the app then cannot import.

use std::path::{Path, PathBuf};

pub use tape_core::import::{
    ExportTags, ImportError, ImportPlan, Playlist, Prepared, PreparedFile, Source,
};

/// Turns a user's file into a normalized copy and the fields of its track.
/// Touches no database and no network.
///
/// Both calls are slow (disk, CPU) and blocking: the app makes them on
/// threads of its own, one file per `prepare`.
pub trait Importer: Send + Sync {
    /// Find audio and local playlists. Legacy importers can keep listing audio only.
    fn scan(&self, root: &Path) -> Result<ImportPlan, ImportError> {
        Ok(ImportPlan {
            sources: self.list(root)?,
            ..ImportPlan::default()
        })
    }

    /// Read technical audio properties. Called on a blocking worker.
    fn audio_properties(&self, _path: &Path) -> Option<tape_core::import::AudioProperties> {
        None
    }

    /// Validate a user-selected image and write a content-addressed scratch copy.
    fn prepare_image(&self, _path: &Path, _scratch: &Path) -> Result<PreparedFile, ImportError> {
        Err(ImportError::Failed("Artwork editing is unavailable".into()))
    }

    /// Copies the stored `audio` file into `dir`, named `stem` and the
    /// extension of its format, numbered when that name is taken, and
    /// writes `tags` into the copy. Never replaces a file. Blocking.
    fn export(
        &self,
        _audio: &Path,
        _dir: &Path,
        _stem: &str,
        _tags: &ExportTags,
    ) -> Result<PathBuf, ImportError> {
        Err(ImportError::Unsupported("exporting".into()))
    }

    /// The files under `root` (or `root` itself) that may be audio, sorted
    /// by path, without opening any.
    fn list(&self, root: &Path) -> Result<Vec<Source>, ImportError>;

    /// Reads `source` without changing it, and writes its normalized copy,
    /// and its cover if any, into `scratch`.
    fn prepare(&self, source: &Source, scratch: &Path) -> Result<Prepared, ImportError>;
}

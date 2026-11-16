//! The desktop's importer (ADR 0006): `tape-import-export`, as the app's
//! `Importer`.

use std::path::Path;

use tape_app::{ImportError, Importer, Prepared, Source};

pub(crate) struct DesktopImporter;

impl Importer for DesktopImporter {
    fn scan(&self, root: &Path) -> Result<tape_app::ImportPlan, ImportError> {
        tape_import_export::scan(root)
    }

    fn audio_properties(&self, path: &Path) -> Option<tape_core::import::AudioProperties> {
        tape_import_export::audio_properties(path)
    }

    fn prepare_image(
        &self,
        path: &Path,
        scratch: &Path,
    ) -> Result<tape_app::PreparedFile, ImportError> {
        tape_import_export::prepare_image(path, scratch)
    }

    fn export(
        &self,
        audio: &Path,
        dir: &Path,
        stem: &str,
        tags: &tape_app::ExportTags,
    ) -> Result<std::path::PathBuf, ImportError> {
        tape_import_export::export(audio, dir, stem, tags)
    }

    fn list(&self, root: &Path) -> Result<Vec<Source>, ImportError> {
        tape_import_export::list(root)
    }

    fn prepare(&self, source: &Source, scratch: &Path) -> Result<Prepared, ImportError> {
        tape_import_export::prepare(source, scratch)
    }
}

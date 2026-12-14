//! The desktop's importer (ADR 0006): `tape-import-export`, as the app's
//! `Importer`.

use std::path::{Path, PathBuf};

use tape_app::{ExportLayout, ImportError, Importer, Prepared, Source};

pub(crate) struct DesktopImporter;

impl Importer for DesktopImporter {
    fn scan(&self, roots: &[PathBuf]) -> Result<tape_app::ImportPlan, ImportError> {
        tape_import_export::scan(roots)
    }

    fn audio_properties(&self, path: &Path) -> Option<tape_core::import::AudioProperties> {
        tape_import_export::audio_properties(path)
    }

    fn export(
        &self,
        folder: &Path,
        tracks: Vec<tape_app::ExportTrack>,
        playlists: Vec<tape_app::ExportPlaylist>,
        artists: Vec<tape_app::ExportArtist>,
        layout: ExportLayout,
        progress: &dyn Fn(tape_app::ExportProgress),
    ) -> Result<tape_app::ExportReport, ImportError> {
        tape_import_export::export(folder, tracks, playlists, artists, layout, progress)
    }

    fn prepare(&self, source: &Source, scratch: &Path) -> Result<Prepared, ImportError> {
        tape_import_export::prepare(source, scratch)
    }

    fn measure_loudness(&self, path: &Path) -> std::io::Result<Option<tape_core::Loudness>> {
        tape_import_export::measure(path)
    }

    fn waveform(&self, path: &Path, bars: usize) -> std::io::Result<Option<Vec<u8>>> {
        tape_import_export::waveform(path, bars)
    }
}

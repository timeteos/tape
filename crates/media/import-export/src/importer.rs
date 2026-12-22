use std::path::{Path, PathBuf};

use tape_core::import::{ExportLayout, ImportError, Importer, Prepared, Source};

pub struct FileImporter;

impl Importer for FileImporter {
    fn scan(&self, roots: &[PathBuf]) -> Result<tape_core::import::ImportPlan, ImportError> {
        crate::scan(roots)
    }

    fn audio_properties(&self, path: &Path) -> Option<tape_core::import::AudioProperties> {
        crate::audio_properties(path)
    }

    fn export(
        &self,
        folder: &Path,
        tracks: Vec<tape_core::import::ExportTrack>,
        playlists: Vec<tape_core::import::ExportPlaylist>,
        artists: Vec<tape_core::import::ExportArtist>,
        layout: ExportLayout,
        progress: &dyn Fn(tape_core::import::ExportProgress),
    ) -> Result<tape_core::import::ExportReport, ImportError> {
        crate::export(folder, tracks, playlists, artists, layout, progress)
    }

    fn export_track(
        &self,
        audio: &Path,
        folder: &Path,
        stem: &str,
        tags: &tape_core::import::ExportTags,
    ) -> Result<PathBuf, ImportError> {
        crate::export_track(audio, folder, stem, tags)
    }

    fn prepare(&self, source: &Source, scratch: &Path) -> Result<Prepared, ImportError> {
        crate::prepare(source, scratch)
    }

    fn measure_loudness(&self, path: &Path) -> std::io::Result<Option<tape_core::Loudness>> {
        crate::measure(path)
    }

    fn waveform(&self, path: &Path, bars: usize) -> std::io::Result<Option<Vec<u8>>> {
        crate::waveform(path, bars)
    }
}

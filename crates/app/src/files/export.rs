//! Snapshotting catalog metadata and locating local files for the platform exporter.
use std::path::{Path, PathBuf};

use tape_core::{TagQuery, TrackFilter, TrackQuery, TrackSort};

use crate::files::importer::{
    ExportPlaylist, ExportProgress, ExportReport, ExportTags, ExportTrack,
};
use crate::{AppError, AppResult, TapeApp};

impl TapeApp {
    /// Export the open library, reporting progress from the app's worker threads.
    pub async fn export_library(
        &self,
        folder: PathBuf,
        progress: impl Fn(ExportProgress) + Send + Sync + 'static,
    ) -> AppResult<ExportReport> {
        let state = self.app_state()?;
        let importer = self
            .inner
            .services
            .importer
            .clone()
            .ok_or(AppError::Unavailable(
                "Exporting is unavailable on this device",
            ))?;
        let files_path = self.inner.config.files_path.clone();
        let export = async move {
            if inside(&folder, &files_path) {
                return Err(AppError::Invalid(
                    "Choose a folder outside the app's own files".into(),
                ));
            }
            let library = &state.library;
            let mut tracks = Vec::new();
            for track in library.catalog.tracks(TrackQuery::new()).await? {
                let audio = library.files.locate(track.blob_id).await?;
                let cover = match track.cover_art {
                    Some(blob) => library.files.locate(blob).await?,
                    None => None,
                };
                tracks.push(ExportTrack {
                    id: track.id,
                    audio,
                    duration_seconds: track.duration_seconds,
                    tags: ExportTags {
                        title: track.title,
                        artist: track.artist,
                        album: track.album,
                        album_artist: track.album_artist,
                        artist_sort_name: track.artist_sort_name,
                        album_artist_sort_name: track.album_artist_sort_name,
                        track_number: track.track_number,
                        disc_number: track.disc_number,
                        year: track.year,
                        cover,
                    },
                });
            }
            let mut playlists = Vec::new();
            for tag in library.catalog.tags(TagQuery::new()).await? {
                let query = TrackQuery::new()
                    .filter(TrackFilter::has_tag(tag.id))
                    .sort([TrackSort::TagOrder]);
                let image = match tag.image {
                    Some((blob, _)) => library.files.locate(blob).await?,
                    None => None,
                };
                playlists.push(ExportPlaylist {
                    image,
                    description: tag.description,
                    name: tag.display_name,
                    tracks: library.catalog.track_ids(query).await?,
                });
            }
            tokio::task::spawn_blocking(move || {
                importer.export(&folder, tracks, playlists, &progress)
            })
            .await
            .map_err(|error| AppError::Failed(error.to_string()))?
            .map_err(|error| AppError::Failed(error.to_string()))
        };
        self.inner
            .runtime
            .spawn(export)
            .await
            .map_err(|error| AppError::Failed(error.to_string()))?
    }
}

fn inside(path: &Path, parent: &Path) -> bool {
    match (path.canonicalize(), parent.canonicalize()) {
        (Ok(path), Ok(parent)) => path.starts_with(parent),
        _ => false,
    }
}

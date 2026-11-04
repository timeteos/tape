//! What the playback engine reads a library through: the catalog for the
//! tracks and their listens, the device storage for their files.

use tape_catalog::{Catalog, CatalogError};
use tape_core::TrackId;
use tape_playback::{
    PlaybackCatalog, PlaybackError, PlaybackErrorKind, ResolvedPlaybackSource, ResolvedTrack,
};
use tape_storage::Storage;

pub(crate) struct LibraryPlayback {
    pub(crate) catalog: Catalog,
    pub(crate) files: Storage,
}

impl PlaybackCatalog for LibraryPlayback {
    async fn resolve_track_for_playback(
        &self,
        track_id: &TrackId,
    ) -> Result<ResolvedTrack, PlaybackError> {
        let track = self
            .catalog
            .track(track_id)
            .await
            .map_err(catalog_error)?
            .ok_or_else(|| PlaybackError::track_not_playable(track_id, "unknown track"))?;
        let blob = tape_core::ops::BlobId::try_from(&track.blob_id)
            .map_err(|_| PlaybackError::track_not_playable(track_id, "bad blob id"))?;
        // Looking it up keeps the storage true: a file gone is marked
        // missing (ADR 0005, section 3).
        let path = self
            .files
            .locate(blob)
            .await
            .map_err(|error| PlaybackError::new(PlaybackErrorKind::Catalog, error.to_string()))?
            .ok_or_else(|| PlaybackError::track_not_playable(track_id, "not on this device"))?;
        Ok(ResolvedTrack {
            track_id: track.id.clone(),
            title: track.title.clone(),
            artist_name: track.artist.clone(),
            duration_ms: track
                .duration_seconds
                .map(u64::from)
                .map(|seconds| seconds * 1_000),
            source: ResolvedPlaybackSource::LocalPath(path),
        })
    }

    async fn record_listen_for_playback(
        &self,
        track_id: &TrackId,
        count: u64,
    ) -> Result<(), PlaybackError> {
        self.catalog
            .record_listen(track_id, u32::try_from(count).unwrap_or(u32::MAX))
            .await
            .map_err(catalog_error)?;
        Ok(())
    }

    async fn record_listening_time_for_playback(
        &self,
        track_id: &TrackId,
        seconds: u64,
    ) -> Result<(), PlaybackError> {
        self.catalog
            .record_listening_time(track_id, u32::try_from(seconds).unwrap_or(u32::MAX))
            .await
            .map_err(catalog_error)?;
        Ok(())
    }
}

fn catalog_error(error: CatalogError) -> PlaybackError {
    PlaybackError::new(
        PlaybackErrorKind::Catalog,
        format!("catalog error: {error}"),
    )
}

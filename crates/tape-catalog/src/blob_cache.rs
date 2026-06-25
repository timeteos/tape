use std::path::PathBuf;

use libsql::params;
use tape_core::{BlobId, TrackId, TrackSource};
use tape_playback::{
    PlaybackCatalog, PlaybackError, PlaybackErrorKind, ResolvedPlaybackSource, ResolvedTrack,
};

use crate::catalog::Catalog;
use crate::types::{BlobCacheEntry, BlobCacheStatus};
use crate::util::now_ms;
use crate::{CatalogError, TrackPlaybackView};

impl Catalog {
    pub async fn resolved_playback_track(
        &self,
        track_id: &TrackId,
    ) -> Result<Option<ResolvedTrack>, CatalogError> {
        let Some(track) = self.track(track_id).await? else {
            return Ok(None);
        };

        let cached_path = self
            .blob_entry(&track.blob_id)
            .await?
            .filter(|entry| entry.status == BlobCacheStatus::Present)
            .and_then(|entry| entry.local_path)
            .filter(|path| path.exists());
        let local_path = cached_path.or_else(|| match &track.source {
            TrackSource::LocalFile { path } if path.exists() => Some(path.clone()),
            _ => None,
        });

        Ok(local_path.map(|path| ResolvedTrack {
            track_id: track.id.clone(),
            title: track.title.clone(),
            artist_name: track.artist_name.clone(),
            duration_ms: track
                .duration_seconds
                .map(u64::from)
                .map(|seconds| seconds * 1_000),
            source: ResolvedPlaybackSource::LocalPath(path),
        }))
    }

    pub async fn playback_track(
        &self,
        track_id: &TrackId,
    ) -> Result<Option<TrackPlaybackView>, CatalogError> {
        let Some(track) = self.track(track_id).await? else {
            return Ok(None);
        };
        let cached = self.blob_entry(&track.blob_id).await?.is_some_and(|entry| {
            entry.status == BlobCacheStatus::Present
                && entry.local_path.is_some_and(|path| path.exists())
        });
        let playable_locally =
            cached || matches!(&track.source, TrackSource::LocalFile { path } if path.exists());
        Ok(Some(TrackPlaybackView {
            track,
            playable_locally,
        }))
    }

    pub async fn blob_entry(
        &self,
        blob_id: &BlobId,
    ) -> Result<Option<BlobCacheEntry>, CatalogError> {
        let mut rows = self
            .inner
            .connection
            .query(
                "SELECT status, local_path, size_bytes FROM blob_cache WHERE blob_id = ?1 LIMIT 1",
                params![blob_id.0.as_str()],
            )
            .await?;
        let Some(row) = rows.next().await? else {
            return Ok(None);
        };
        Ok(Some(BlobCacheEntry {
            blob_id: blob_id.clone(),
            status: blob_status(row.get::<String>(0)?)?,
            local_path: row.get::<Option<String>>(1)?.map(PathBuf::from),
            size_bytes: row.get::<Option<i64>>(2)?.map(|value| value as u64),
        }))
    }

    pub async fn upsert_blob_entry(&self, entry: BlobCacheEntry) -> Result<(), CatalogError> {
        self.inner
            .connection
            .execute(
                r#"
                INSERT INTO blob_cache (blob_id, status, local_path, size_bytes, updated_at_ms)
                VALUES (?1, ?2, ?3, ?4, ?5)
                ON CONFLICT(blob_id) DO UPDATE SET
                    status = excluded.status,
                    local_path = excluded.local_path,
                    size_bytes = excluded.size_bytes,
                    updated_at_ms = excluded.updated_at_ms
                "#,
                params![
                    entry.blob_id.0.as_str(),
                    blob_status_text(&entry.status),
                    entry
                        .local_path
                        .as_ref()
                        .map(|path| path.to_string_lossy().to_string()),
                    entry.size_bytes.map(|value| value as i64),
                    now_ms()?
                ],
            )
            .await?;
        Ok(())
    }

    pub async fn upsert_blob_entries(
        &self,
        entries: Vec<BlobCacheEntry>,
    ) -> Result<(), CatalogError> {
        if entries.is_empty() {
            return Ok(());
        }

        eprintln!(
            "[tape-catalog] upserting {} blob cache entries",
            entries.len()
        );
        let _guard = self.inner.mutation_lock.lock().await;
        let tx = self.inner.connection.transaction().await?;
        let timestamp_ms = now_ms()?;

        for entry in entries {
            tx.execute(
                r#"
                INSERT INTO blob_cache (blob_id, status, local_path, size_bytes, updated_at_ms)
                VALUES (?1, ?2, ?3, ?4, ?5)
                ON CONFLICT(blob_id) DO UPDATE SET
                    status = excluded.status,
                    local_path = excluded.local_path,
                    size_bytes = excluded.size_bytes,
                    updated_at_ms = excluded.updated_at_ms
                "#,
                params![
                    entry.blob_id.0.as_str(),
                    blob_status_text(&entry.status),
                    entry
                        .local_path
                        .as_ref()
                        .map(|path| path.to_string_lossy().to_string()),
                    entry.size_bytes.map(|value| value as i64),
                    timestamp_ms
                ],
            )
            .await?;
        }

        tx.commit().await?;
        eprintln!("[tape-catalog] blob cache batch committed");
        Ok(())
    }

    pub async fn reset_downloading_blobs_to_missing(&self) -> Result<u64, CatalogError> {
        let changed = self
            .inner
            .connection
            .execute(
                r#"
                UPDATE blob_cache
                SET
                    status = 'missing',
                    local_path = NULL,
                    size_bytes = NULL,
                    updated_at_ms = ?1
                WHERE status = 'downloading'
                "#,
                params![now_ms()?],
            )
            .await?;

        Ok(changed)
    }

    pub async fn local_storage_bytes(&self) -> Result<u64, CatalogError> {
        let mut rows = self
            .inner
            .connection
            .query(
                r#"
                SELECT COALESCE(SUM(size_bytes), 0)
                FROM blob_cache
                WHERE status = 'present'
                "#,
                params![],
            )
            .await?;
        let Some(row) = rows.next().await? else {
            return Ok(0);
        };
        Ok(row.get::<Option<i64>>(0)?.unwrap_or_default().max(0) as u64)
    }
}

impl PlaybackCatalog for Catalog {
    async fn resolve_track_for_playback(
        &self,
        track_id: &TrackId,
    ) -> Result<ResolvedTrack, PlaybackError> {
        self.resolved_playback_track(track_id)
            .await
            .map_err(catalog_error_to_playback_error)?
            .ok_or_else(|| PlaybackError::track_not_playable(track_id, "missing local path"))
    }

    async fn record_listen_for_playback(
        &self,
        track_id: &TrackId,
        count: u64,
    ) -> Result<(), PlaybackError> {
        self.record_listen(track_id.clone(), count)
            .await
            .map_err(catalog_error_to_playback_error)?;
        Ok(())
    }

    async fn record_listening_time_for_playback(
        &self,
        track_id: &TrackId,
        seconds: u64,
    ) -> Result<(), PlaybackError> {
        self.record_listening_time(track_id.clone(), seconds)
            .await
            .map_err(catalog_error_to_playback_error)?;
        Ok(())
    }
}

fn blob_status(value: String) -> Result<BlobCacheStatus, CatalogError> {
    match value.as_str() {
        "missing" => Ok(BlobCacheStatus::Missing),
        "downloading" => Ok(BlobCacheStatus::Downloading),
        "present" => Ok(BlobCacheStatus::Present),
        other => Err(CatalogError::Database(format!(
            "unknown blob cache status {other}"
        ))),
    }
}

fn blob_status_text(status: &BlobCacheStatus) -> &'static str {
    match status {
        BlobCacheStatus::Missing => "missing",
        BlobCacheStatus::Downloading => "downloading",
        BlobCacheStatus::Present => "present",
    }
}

fn catalog_error_to_playback_error(error: CatalogError) -> PlaybackError {
    PlaybackError::new(
        PlaybackErrorKind::Catalog,
        format!("catalog error: {error}"),
    )
}

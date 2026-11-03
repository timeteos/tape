use std::collections::HashSet;
use std::path::{Path, PathBuf};

use libsql::params;
use tape_core::{BlobId, TrackFilter, TrackId, TrackQuery};
use tape_playback::{
    PlaybackCatalog, PlaybackError, PlaybackErrorKind, ResolvedPlaybackSource, ResolvedTrack,
};

use crate::CatalogError;
use crate::catalog::Catalog;
use crate::types::{BlobCacheEntry, BlobCacheStatus, FileRole, MissingFile};
use crate::util::now_ms;

impl Catalog {
    pub async fn resolved_playback_track(
        &self,
        track_id: &TrackId,
    ) -> Result<Option<ResolvedTrack>, CatalogError> {
        let Some(track) = self.track(track_id).await? else {
            return Ok(None);
        };

        let local_path = self
            .blob_entry(&track.blob_id)
            .await?
            .filter(|entry| entry.status == BlobCacheStatus::Present)
            .and_then(|entry| entry.local_path)
            .filter(|path| path.exists());

        Ok(local_path.map(|path| ResolvedTrack {
            track_id: track.id.clone(),
            title: track.title.clone(),
            artist_name: track.artist.clone(),
            duration_ms: track
                .duration_seconds
                .map(u64::from)
                .map(|seconds| seconds * 1_000),
            source: ResolvedPlaybackSource::LocalPath(path),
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
            status: blob_status(&row.get::<String>(0)?)?,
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
                    now_ms() as i64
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
        let tx = self.inner.connection.transaction().await?;
        let timestamp_ms = now_ms() as i64;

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

    /// The files of the tracks matching `filter` that this device does
    /// not have (not recorded, or recorded but gone from the disk): their
    /// audio, then their covers, each once, in the tracks' order.
    pub async fn missing_files(
        &self,
        filter: TrackFilter,
    ) -> Result<Vec<MissingFile>, CatalogError> {
        let query = crate::query_sql::tracks_query(TrackQuery {
            filter,
            ..TrackQuery::new()
        })?;
        let connection = &self.inner.connection;
        let mut rows = connection
            .query(&query.sql, libsql::params_from_iter(query.params))
            .await?;
        let mut audio = Vec::new();
        let mut covers = Vec::new();
        while let Some(row) = rows.next().await? {
            audio.push(MissingFile {
                blob_id: BlobId(row.get(1)?),
                role: FileRole::Audio,
                size_bytes: row.get::<i64>(2)? as u64,
            });
            if let (Some(blob), Some(size)) =
                (row.get::<Option<String>>(13)?, row.get::<Option<i64>>(14)?)
            {
                covers.push(MissingFile {
                    blob_id: BlobId(blob),
                    role: FileRole::Cover,
                    size_bytes: size as u64,
                });
            }
        }
        drop(rows);

        // Only the candidates are looked up, and only theirs are checked on
        // disk: a track's batch costs one track.
        let mut seen = HashSet::new();
        let candidates: Vec<MissingFile> = audio
            .into_iter()
            .chain(covers)
            .filter(|file| seen.insert(file.blob_id.clone()))
            .collect();
        let mut here = HashSet::new();
        for chunk in candidates.chunks(500) {
            let placeholders = vec!["?"; chunk.len()].join(", ");
            let sql = format!(
                "SELECT blob_id, local_path FROM blob_cache \
                 WHERE status = 'present' AND blob_id IN ({placeholders})"
            );
            let ids: Vec<String> = chunk.iter().map(|file| file.blob_id.0.clone()).collect();
            let mut rows = connection
                .query(&sql, libsql::params_from_iter(ids))
                .await?;
            while let Some(row) = rows.next().await? {
                let path: Option<String> = row.get(1)?;
                if path.is_some_and(|path| Path::new(&path).exists()) {
                    here.insert(row.get::<String>(0)?);
                }
            }
        }
        Ok(candidates
            .into_iter()
            .filter(|file| !here.contains(&file.blob_id.0))
            .collect())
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
        self.record_listen(track_id, u32::try_from(count).unwrap_or(u32::MAX))
            .await
            .map_err(catalog_error_to_playback_error)?;
        Ok(())
    }

    async fn record_listening_time_for_playback(
        &self,
        track_id: &TrackId,
        seconds: u64,
    ) -> Result<(), PlaybackError> {
        self.record_listening_time(track_id, u32::try_from(seconds).unwrap_or(u32::MAX))
            .await
            .map_err(catalog_error_to_playback_error)?;
        Ok(())
    }
}

pub(crate) fn blob_status(value: &str) -> Result<BlobCacheStatus, CatalogError> {
    match value {
        "missing" => Ok(BlobCacheStatus::Missing),
        "present" => Ok(BlobCacheStatus::Present),
        other => Err(CatalogError::Database(format!(
            "unknown blob cache status {other}"
        ))),
    }
}

fn blob_status_text(status: &BlobCacheStatus) -> &'static str {
    match status {
        BlobCacheStatus::Missing => "missing",
        BlobCacheStatus::Present => "present",
    }
}

fn catalog_error_to_playback_error(error: CatalogError) -> PlaybackError {
    PlaybackError::new(
        PlaybackErrorKind::Catalog,
        format!("catalog error: {error}"),
    )
}

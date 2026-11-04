//! Which files a library needs. Where they are on this device is the
//! device storage's business (ADR 0003), not the library's.

use std::collections::HashSet;

use libsql::params_from_iter;

use tape_core::{BlobId, TrackFilter, TrackQuery};

use crate::CatalogError;
use crate::catalog::Catalog;
use crate::types::{FileRole, NeededFile};

impl Catalog {
    /// The files of the tracks matching `filter`: their audio, then the
    /// covers they show (their own, or their album's), each once, in the
    /// tracks' order.
    pub async fn files(&self, filter: TrackFilter) -> Result<Vec<NeededFile>, CatalogError> {
        let query = crate::query_sql::track_view_rows_query(TrackQuery {
            filter,
            ..TrackQuery::new()
        })?;
        let mut rows = self
            .inner
            .connection
            .query(&query.sql, libsql::params_from_iter(query.params))
            .await?;
        let mut audio = Vec::new();
        let mut covers = Vec::new();
        while let Some(row) = rows.next().await? {
            audio.push(NeededFile {
                blob_id: BlobId(row.get(1)?),
                role: FileRole::Audio,
                size_bytes: row.get::<i64>(2)? as u64,
            });
            if let (Some(blob), Some(size)) =
                (row.get::<Option<String>>(8)?, row.get::<Option<i64>>(9)?)
            {
                covers.push(NeededFile {
                    blob_id: BlobId(blob),
                    role: FileRole::Cover,
                    size_bytes: size as u64,
                });
            }
        }
        let mut seen = HashSet::new();
        Ok(audio
            .into_iter()
            .chain(covers)
            .filter(|file| seen.insert(file.blob_id.clone()))
            .collect())
    }

    /// Of these blobs, those a live track uses, as its audio or its cover.
    pub async fn used_among(&self, blobs: &[BlobId]) -> Result<HashSet<BlobId>, CatalogError> {
        let mut used = HashSet::new();
        for chunk in blobs.chunks(400) {
            let placeholders = vec!["?"; chunk.len()].join(", ");
            let sql = format!(
                "SELECT blob_id FROM tracks WHERE blob_id IN ({placeholders}) \
                 UNION SELECT cover_blob_id FROM tracks WHERE cover_blob_id IN ({placeholders})"
            );
            let ids: Vec<String> = chunk
                .iter()
                .chain(chunk.iter())
                .map(|blob| blob.0.clone())
                .collect();
            let mut rows = self
                .inner
                .connection
                .query(&sql, params_from_iter(ids))
                .await?;
            while let Some(row) = rows.next().await? {
                used.insert(BlobId(row.get(0)?));
            }
        }
        Ok(used)
    }
}

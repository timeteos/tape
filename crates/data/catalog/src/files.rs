//! Which files a library needs. Where they are on this device is the
//! device storage's business (ADR 0003), not the library's.

use std::collections::HashSet;

use tape_core::{BlobId, TrackFilter, TrackQuery};
use turso::params_from_iter;

use crate::CatalogError;
use crate::catalog::Catalog;
use crate::types::{FileRole, NeededFile};

impl Catalog {
    /// The files of the tracks matching `filter`: their audio, then the
    /// covers they show (their own, or their album's), each once, in the
    /// tracks' order.
    pub async fn files(&self, filter: TrackFilter) -> Result<Vec<NeededFile>, CatalogError> {
        let rows = self
            .track_view_rows(TrackQuery {
                filter,
                ..TrackQuery::new()
            })
            .await?;
        let mut audio = Vec::new();
        let mut covers = Vec::new();
        for row in rows {
            if let (Some(blob), Some(size)) = (row.blob_id, row.blob_size_bytes) {
                audio.push(NeededFile {
                    blob_id: blob,
                    role: FileRole::Audio,
                    size_bytes: size,
                });
            }
            if let (Some(blob), Some(size)) = (row.artwork_blob_id, row.artwork_size_bytes) {
                covers.push(NeededFile {
                    blob_id: blob,
                    role: FileRole::Cover,
                    size_bytes: size,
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
                .readers
                .query(&sql, params_from_iter(ids))
                .await?;
            while let Some(row) = rows.next().await? {
                used.insert(BlobId(row.get(0)?));
            }
        }
        Ok(used)
    }
}

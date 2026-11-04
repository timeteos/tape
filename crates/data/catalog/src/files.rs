//! Which files a library needs. Where they are on this device is the
//! device storage's business (ADR 0003), not the library's.

use std::collections::HashSet;

use tape_core::{BlobId, TrackFilter, TrackQuery};

use crate::CatalogError;
use crate::catalog::Catalog;
use crate::types::{FileRole, NeededFile};

impl Catalog {
    /// The files of the tracks matching `filter`: their audio, then their
    /// covers, each once, in the tracks' order.
    pub async fn files(&self, filter: TrackFilter) -> Result<Vec<NeededFile>, CatalogError> {
        let query = crate::query_sql::tracks_query(TrackQuery {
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
                (row.get::<Option<String>>(13)?, row.get::<Option<i64>>(14)?)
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
}

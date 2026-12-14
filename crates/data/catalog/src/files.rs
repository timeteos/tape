//! Which files a library needs. Where they are on this device is the
//! device storage's business (ADR 0003), not the library's; what the
//! library keeps of it (which tracks have their file here, `on_device`, and
//! what is being downloaded, the `downloading` table) is enough to count a
//! collection's files in one query. The app keeps both (see `schema`).

use std::collections::{HashMap, HashSet};

use tape_core::ops::{DeviceId, MAX_FILES_PER_OPERATION};
use tape_core::{AlbumId, ArtistId, BlobId, TagId, TrackFilter, TrackId, TrackQuery};
use turso::{Connection, Value, params_from_iter};

use crate::CatalogError;
use crate::catalog::Catalog;
use crate::log::device_to_sql;
use crate::projection::{padded_blob_keys, shape_len};
use crate::query_sql::{self, FILES_COLUMNS, WITH_DOWNLOADING};
use crate::types::{
    CollectionFiles, CollectionKind, FileRole, NeededFile, RemovalCounts, StoredCollection,
};
use crate::util::{invalid_id, option_blob};

/// The tracks being downloaded, joined to `tracks` (a table, or a derived
/// table aliased `tracks`).
fn dl_from(tracks: &str) -> String {
    format!("FROM downloading CROSS JOIN {tracks} ON tracks.blob_id = downloading.blob_id")
}

/// The same, for the downloads queued and not started.
fn pending_from(tracks: &str) -> String {
    format!(
        "FROM pending_downloads CROSS JOIN {tracks} ON tracks.blob_id = pending_downloads.blob_id
         WHERE NOT EXISTS (SELECT 1 FROM downloading WHERE downloading.blob_id = pending_downloads.blob_id)"
    )
}

/// `?1, …, ?n`: numbered, as the same values are read in each subquery.
fn numbered_placeholders(n: usize) -> String {
    (1..=n)
        .map(|n| format!("?{n}"))
        .collect::<Vec<_>>()
        .join(", ")
}

/// The query of [`Catalog::materialized_files_by`]: the downloads are only
/// counted while there are some.
fn files_sql(
    view: &str,
    track_key: &str,
    placeholders: &str,
    tracks: &str,
    active_transfers: bool,
) -> String {
    if active_transfers {
        format!(
            "SELECT files.id, files.tracks, files.local_tracks, d.n, p.n, files.bytes, files.local_bytes
             FROM {view} AS files
             LEFT JOIN (
                SELECT tracks.{track_key} AS id, COUNT(*) AS n {}
                GROUP BY tracks.{track_key}
             ) AS d ON d.id = files.id
             LEFT JOIN (
                SELECT tracks.{track_key} AS id, COUNT(*) AS n {}
                GROUP BY tracks.{track_key}
             ) AS p ON p.id = files.id
             WHERE files.id IN ({placeholders})",
            dl_from(tracks),
            pending_from(tracks),
        )
    } else {
        format!(
            "SELECT id, tracks, local_tracks, 0, 0, bytes, local_bytes
             FROM {view}
             WHERE id IN ({placeholders})"
        )
    }
}

impl Catalog {
    /// The query plan of [`Catalog::artist_files`] for one artist while
    /// downloads are active (the performance test checks it reads no table).
    #[doc(hidden)]
    pub async fn artist_files_plan_for_tests(
        &self,
        artist: &ArtistId,
    ) -> Result<Vec<String>, CatalogError> {
        let tracks = crate::grouping::artist_tracks("tracks", Some("?1"));
        let sql = files_sql("artist_files", "artist_key", "?1", &tracks, true);
        let mut rows = self
            .inner
            .readers
            .query(&format!("EXPLAIN QUERY PLAN {sql}"), [artist.0.clone()])
            .await?;
        let mut plan = Vec::new();
        while let Some(row) = rows.next().await? {
            plan.push(row.get::<String>(row.column_count() - 1)?);
        }
        Ok(plan)
    }

    /// The audio files of the tracks matching `filter` (`All`: the library).
    pub async fn collection_files(
        &self,
        filter: &TrackFilter,
    ) -> Result<CollectionFiles, CatalogError> {
        if *filter == TrackFilter::All {
            let sql = format!(
                "SELECT SUM(tracks), SUM(local_tracks), (SELECT COUNT(*) {}), (SELECT COUNT(*) {}),
                        SUM(bytes), SUM(local_bytes) FROM albums",
                dl_from("tracks"),
                pending_from("tracks"),
            );
            let mut rows = self.inner.readers.query(&sql, ()).await?;
            return match rows.next().await? {
                Some(row) => files_from(&row, 0),
                None => Ok(CollectionFiles::default()),
            };
        }
        let query = query_sql::tracks_where(
            &format!("SELECT {FILES_COLUMNS} FROM tracks {WITH_DOWNLOADING}"),
            filter,
            &[],
        )?;
        let mut rows = self
            .inner
            .readers
            .query(&query.sql, params_from_iter(query.params))
            .await?;
        match rows.next().await? {
            Some(row) => files_from(&row, 0),
            None => Ok(CollectionFiles::default()),
        }
    }

    /// Each track matching `filter`, with its audio file, in no order.
    pub async fn track_audio(
        &self,
        filter: &TrackFilter,
    ) -> Result<Vec<(TrackId, Option<BlobId>)>, CatalogError> {
        let query =
            query_sql::tracks_where("SELECT tracks.id, tracks.blob_id FROM tracks", filter, &[])?;
        let mut rows = self
            .inner
            .readers
            .query(&query.sql, params_from_iter(query.params))
            .await?;
        let mut tracks = Vec::new();
        while let Some(row) = rows.next().await? {
            tracks.push((TrackId(row.get(0)?), option_blob(row.get(1)?)?));
        }
        Ok(tracks)
    }

    /// The audio files of each of these albums that has tracks.
    pub async fn album_files(
        &self,
        albums: &[AlbumId],
    ) -> Result<HashMap<AlbumId, CollectionFiles>, CatalogError> {
        let ids = albums.iter().map(|album| album.0.clone()).collect();
        let files = self
            .materialized_files_by("albums", "album_id", ids, |_| "tracks".to_owned())
            .await?;
        Ok(files.into_iter().map(|(id, f)| (AlbumId(id), f)).collect())
    }

    /// The audio files of each of these artists' tracks (as `TrackFilter::Artists`).
    pub async fn artist_files(
        &self,
        artists: &[ArtistId],
    ) -> Result<HashMap<ArtistId, CollectionFiles>, CatalogError> {
        let ids = artists.iter().map(|artist| artist.0.clone()).collect();
        let files = self
            .materialized_files_by("artist_files", "artist_key", ids, |ids| {
                crate::grouping::artist_tracks("tracks", Some(ids))
            })
            .await?;
        Ok(files.into_iter().map(|(id, f)| (ArtistId(id), f)).collect())
    }

    pub(crate) async fn has_active_transfers(&self) -> Result<bool, CatalogError> {
        let mut rows = self
            .inner
            .readers
            .query_cached(
                "SELECT EXISTS(SELECT 1 FROM downloading) OR EXISTS(SELECT 1 FROM pending_downloads)",
                (),
            )
            .await?;
        let active: i64 = match rows.next().await? {
            Some(row) => row.get(0)?,
            None => 0,
        };
        Ok(active != 0)
    }

    /// The files of the collections `ids` of a materialized `view`, with what
    /// is being downloaded counted over `tracks(ids)` (a table, or a derived
    /// table aliased `tracks`, of the rows of the collections whose values
    /// are the placeholders `ids`) grouped by its column `track_key`.
    async fn materialized_files_by(
        &self,
        view: &str,
        track_key: &str,
        mut ids: Vec<String>,
        tracks: impl Fn(&str) -> String,
    ) -> Result<HashMap<String, CollectionFiles>, CatalogError> {
        ids.sort_unstable();
        ids.dedup();
        if ids.is_empty() {
            return Ok(HashMap::new());
        }
        let active_transfers = self.has_active_transfers().await?;
        let mut found = HashMap::new();
        for chunk in ids.chunks(400) {
            let placeholders = numbered_placeholders(chunk.len());
            let tracks = tracks(&placeholders);
            let sql = files_sql(view, track_key, &placeholders, &tracks, active_transfers);
            let mut rows = self
                .inner
                .readers
                .query(&sql, params_from_iter(chunk.to_vec()))
                .await?;
            while let Some(row) = rows.next().await? {
                found.insert(row.get(0)?, files_from(&row, 1)?);
            }
        }
        Ok(found)
    }

    /// The audio files of the tracks carrying each of these tags.
    pub async fn tag_files(
        &self,
        tags: &[TagId],
    ) -> Result<HashMap<TagId, CollectionFiles>, CatalogError> {
        Ok(self
            .tag_files_with_duration(tags)
            .await?
            .into_iter()
            .map(|(id, (files, _))| (id, files))
            .collect())
    }

    /// The audio files and total duration (seconds) of the tracks carrying each
    /// of these tags, computed in one pass.
    pub async fn tag_files_with_duration(
        &self,
        tags: &[TagId],
    ) -> Result<HashMap<TagId, (CollectionFiles, u64)>, CatalogError> {
        let mut ids: Vec<_> = tags.to_vec();
        ids.sort_unstable_by(|a, b| a.0.cmp(&b.0));
        ids.dedup();
        let mut found = HashMap::new();
        for chunk in ids.chunks(400) {
            let placeholders = vec!["?"; chunk.len()].join(", ");
            let sql = format!(
                "SELECT members.tag_id, {FILES_COLUMNS}, COALESCE(SUM(tracks.duration_seconds), 0) FROM (
                    SELECT DISTINCT tag_id, track_id FROM track_tag_associations
                    WHERE tag_id IN ({placeholders})
                 ) AS members
                 CROSS JOIN tracks ON tracks.id = members.track_id
                 {WITH_DOWNLOADING}
                 GROUP BY members.tag_id"
            );
            let ids: Vec<_> = chunk.iter().map(|tag| tag.0.clone()).collect();
            let mut rows = self
                .inner
                .readers
                .query(&sql, params_from_iter(ids))
                .await?;
            while let Some(row) = rows.next().await? {
                let files = files_from(&row, 1)?;
                let duration = row.get::<i64>(7)?.max(0) as u64;
                found.insert(TagId(row.get(0)?), (files, duration));
            }
        }
        Ok(found)
    }

    /// The albums, artists or tags with audio files on this device, the
    /// largest first: what can be removed to free space.
    pub async fn stored_collections(
        &self,
        kind: CollectionKind,
    ) -> Result<Vec<StoredCollection>, CatalogError> {
        let album_name = crate::grouping::album_label("MIN(tracks.album)");
        let artist_name = crate::grouping::artist_label("MIN(tracks.artist_name)");
        let artist_tracks = crate::grouping::artist_tracks("tracks", None);
        let (key, name, from) = match kind {
            CollectionKind::Album => ("tracks.album_id", album_name.as_str(), "tracks"),
            CollectionKind::Artist => (
                "tracks.artist_key",
                artist_name.as_str(),
                artist_tracks.as_str(),
            ),
            CollectionKind::Tag => (
                "track_tags.tag_id",
                "MIN(tags.display_name)",
                "track_tags JOIN tracks ON tracks.id = track_tags.track_id \
                 JOIN tags ON tags.id = track_tags.tag_id",
            ),
        };
        // Columns: the key, the name, then `FILES_COLUMNS`; the 8th is the
        // bytes here.
        let sql = format!(
            "SELECT {key}, {name}, {FILES_COLUMNS} FROM {from} {WITH_DOWNLOADING} \
             WHERE {key} IS NOT NULL GROUP BY {key} \
             HAVING SUM(CASE WHEN tracks.on_device = 1 THEN tracks.size ELSE 0 END) > 0 \
             ORDER BY 8 DESC, 2"
        );
        let mut rows = self.inner.readers.query(&sql, ()).await?;
        let mut found = Vec::new();
        while let Some(row) = rows.next().await? {
            found.push(StoredCollection {
                id: row.get(0)?,
                name: row.get::<Option<String>>(1)?.unwrap_or_default(),
                files: files_from(&row, 2)?,
            });
        }
        Ok(found)
    }

    /// Of the tracks matching `filter`, those whose audio file this device
    /// neither has nor downloads: how many, and their bytes.
    pub async fn to_download(&self, filter: &TrackFilter) -> Result<(u32, u64), CatalogError> {
        let query = query_sql::tracks_where(
            &format!("SELECT COUNT(*), SUM(tracks.size) FROM tracks {WITH_DOWNLOADING}"),
            filter,
            &[
                "tracks.on_device = 0",
                "downloading.blob_id IS NULL",
                "pending_downloads.blob_id IS NULL",
            ],
        )?;
        let mut rows = self
            .inner
            .readers
            .query(&query.sql, params_from_iter(query.params))
            .await?;
        let Some(row) = rows.next().await? else {
            return Ok((0, 0));
        };
        Ok((count(&row, 0)?, bytes(&row, 1)?))
    }

    /// The names of the other members that reported having at least one of
    /// the files `to_download` counts: where a download can come from. A
    /// report, not a promise (ADR 0001, `AcquiredFiles`).
    pub async fn download_sources(
        &self,
        filter: &TrackFilter,
    ) -> Result<Vec<String>, CatalogError> {
        let blobs = query_sql::tracks_where(
            &format!("SELECT tracks.blob_id FROM tracks {WITH_DOWNLOADING}"),
            filter,
            &[
                "tracks.on_device = 0",
                "downloading.blob_id IS NULL",
                "pending_downloads.blob_id IS NULL",
            ],
        )?;
        let sql = format!(
            "SELECT devices.name FROM devices
             WHERE devices.local = 0 AND devices.removed = 0
               AND EXISTS (SELECT 1 FROM remote_storage
                           WHERE remote_storage.device = devices.id
                             AND remote_storage.blob_id IN ({}))
             ORDER BY devices.name COLLATE NOCASE, devices.id",
            blobs.sql
        );
        let mut rows = self
            .inner
            .readers
            .query(&sql, params_from_iter(blobs.params))
            .await?;
        let mut names = Vec::new();
        while let Some(row) = rows.next().await? {
            names.push(row.get(0)?);
        }
        Ok(names)
    }

    /// The audio files of the tracks matching `filter` that this device neither
    /// has nor downloads: each blob once, with its size, in the order of the
    /// blobs (so that a cut by size falls at the same place every time).
    pub async fn audio_to_download(
        &self,
        filter: &TrackFilter,
    ) -> Result<Vec<NeededFile>, CatalogError> {
        let query = query_sql::tracks_where(
            &format!("SELECT tracks.blob_id, MAX(tracks.size) FROM tracks {WITH_DOWNLOADING}"),
            filter,
            &[
                "tracks.on_device = 0",
                "downloading.blob_id IS NULL",
                "pending_downloads.blob_id IS NULL",
            ],
        )?;
        let sql = format!(
            "{} GROUP BY tracks.blob_id ORDER BY tracks.blob_id",
            query.sql
        );
        let mut rows = self
            .inner
            .readers
            .query(&sql, params_from_iter(query.params))
            .await?;
        let mut files = Vec::new();
        while let Some(row) = rows.next().await? {
            let blob: String = row.get(0)?;
            files.push(NeededFile {
                blob_id: BlobId::parse_text(&blob).map_err(invalid_id)?,
                role: FileRole::Audio,
                size_bytes: bytes(&row, 1)?,
            });
        }
        Ok(files)
    }

    /// Removal counts from this catalog's file reports, with automatic downloads and
    /// playback protecting every scoped track that shares the same audio.
    pub async fn removal_counts(
        &self,
        scope: &TrackFilter,
        wanted: Option<&TrackFilter>,
        playing: Option<&TrackId>,
    ) -> Result<RemovalCounts, CatalogError> {
        let kept = kept_blobs(wanted.unwrap_or(&TrackFilter::Ids(Vec::new())))?;
        let scoped = query_sql::tracks_where(
            "SELECT tracks.blob_id, COUNT(*) AS scope_tracks,
                    COUNT(CASE WHEN tracks.on_device = 1 THEN 1 END) AS local_tracks,
                    MAX(CASE WHEN tracks.on_device = 1 THEN tracks.size END) AS size
             FROM tracks",
            scope,
            &[],
        )?;
        let sql = format!(
            "WITH kept_blobs AS ({}),
                  scoped AS ({} GROUP BY tracks.blob_id),
                  classified AS (
                      SELECT *,
                             blob_id IN (SELECT blob_id FROM kept_blobs) AS auto_kept,
                             blob_id IS (SELECT blob_id FROM tracks WHERE id = ?) AS by_playback
                      FROM scoped
                  )
             SELECT SUM(scope_tracks),
                    SUM(local_tracks),
                    SUM(CASE WHEN NOT auto_kept AND NOT by_playback THEN local_tracks END),
                    SUM(CASE WHEN NOT auto_kept AND NOT by_playback THEN size END),
                    SUM(CASE WHEN local_tracks > 0 AND NOT auto_kept AND NOT by_playback
                             AND NOT EXISTS (
                                 SELECT 1 FROM remote_storage
                                 JOIN devices ON devices.id = remote_storage.device
                                 WHERE remote_storage.blob_id = classified.blob_id
                                   AND devices.local = 0 AND devices.removed = 0
                             ) THEN local_tracks END),
                    SUM(CASE WHEN auto_kept THEN local_tracks END),
                    SUM(CASE WHEN by_playback THEN local_tracks END)
             FROM classified",
            kept.sql, scoped.sql,
        );
        let params = kept
            .params
            .into_iter()
            .chain(scoped.params)
            .chain([playing.map_or(turso::Value::Null, |id| turso::Value::Text(id.0.clone()))]);
        let mut rows = self
            .inner
            .readers
            .query(&sql, params_from_iter(params))
            .await?;
        let Some(row) = rows.next().await? else {
            return Ok(RemovalCounts::default());
        };
        Ok(RemovalCounts {
            scope_tracks: count(&row, 0)?,
            local_tracks: count(&row, 1)?,
            tracks: count(&row, 2)?,
            bytes: bytes(&row, 3)?,
            last_copies: count(&row, 4)?,
            auto_kept: count(&row, 5)?,
            playing: count(&row, 6)? > 0,
        })
    }

    /// Audio blobs in the scope used by any track wanted for automatic download.
    pub async fn audio_kept_for_download(
        &self,
        scope: &TrackFilter,
        wanted: &TrackFilter,
    ) -> Result<HashSet<BlobId>, CatalogError> {
        let kept = kept_blobs(wanted)?;
        let scoped = query_sql::tracks_where(
            "SELECT DISTINCT tracks.blob_id FROM tracks",
            scope,
            &["tracks.blob_id IN (SELECT blob_id FROM kept_blobs)"],
        )?;
        let sql = format!("WITH kept_blobs AS ({}) {}", kept.sql, scoped.sql);
        let params = params_from_iter(kept.params.into_iter().chain(scoped.params));
        let mut rows = self.inner.readers.query(&sql, params).await?;
        let mut blobs = HashSet::new();
        while let Some(row) = rows.next().await? {
            let blob: String = row.get(0)?;
            blobs.insert(BlobId::parse_text(&blob).map_err(invalid_id)?);
        }
        Ok(blobs)
    }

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
            .filter(|file| seen.insert(file.blob_id))
            .collect())
    }

    /// Every cover or photo a track, tag or artist refers to, each once, including disc covers.
    pub async fn covers(&self) -> Result<Vec<NeededFile>, CatalogError> {
        let mut rows = self
            .inner
            .readers
            .query(
                "SELECT blob, MAX(size) FROM (SELECT cover_blob_id AS blob, cover_size AS size FROM tracks \
                 UNION ALL SELECT image_blob_id AS blob, image_size AS size FROM tags \
                 UNION ALL SELECT image_blob_id AS blob, image_size AS size FROM artist_images \
                 UNION ALL SELECT banner_blob_id AS blob, banner_size AS size FROM artist_images) \
                 WHERE blob IS NOT NULL AND size IS NOT NULL GROUP BY blob",
                (),
            )
            .await?;
        let mut covers = Vec::new();
        while let Some(row) = rows.next().await? {
            let blob: String = row.get(0)?;
            covers.push(NeededFile {
                blob_id: BlobId::parse_text(&blob).map_err(invalid_id)?,
                role: FileRole::Cover,
                size_bytes: row.get::<i64>(1)?.max(0) as u64,
            });
        }
        Ok(covers)
    }

    /// Of these blobs, those a track, tag or artist uses as audio or artwork.
    pub async fn used_among(&self, blobs: &[BlobId]) -> Result<HashSet<BlobId>, CatalogError> {
        let mut used = HashSet::new();
        for chunk in blobs.chunks(400) {
            let placeholders = vec!["?"; chunk.len()].join(", ");
            let sql = format!(
                "SELECT blob_id FROM tracks WHERE blob_id IN ({placeholders}) \
                 UNION SELECT cover_blob_id FROM tracks WHERE cover_blob_id IN ({placeholders}) \
                 UNION SELECT image_blob_id FROM tags WHERE image_blob_id IN ({placeholders}) \
                 UNION SELECT image_blob_id FROM artist_images WHERE image_blob_id IN ({placeholders}) \
                 UNION SELECT banner_blob_id FROM artist_images WHERE banner_blob_id IN ({placeholders})"
            );
            let ids: Vec<String> = chunk
                .iter()
                .chain(chunk.iter())
                .chain(chunk.iter())
                .chain(chunk.iter())
                .chain(chunk.iter())
                .map(|blob| blob.to_text())
                .collect();
            let mut rows = self
                .inner
                .readers
                .query(&sql, params_from_iter(ids))
                .await?;
            while let Some(row) = rows.next().await? {
                let blob: String = row.get(0)?;
                used.insert(BlobId::parse_text(&blob).map_err(invalid_id)?);
            }
        }
        Ok(used)
    }
}

/// The statement and parameters for one list of at most
/// [`MAX_FILES_PER_OPERATION`] blobs. `statement` is given the list's
/// placeholders, numbered after `leading` (its own parameters); the list is
/// padded to its shape ([`shape_len`]), so that each statement is compiled
/// once. A blob repeated by the padding changes nothing: `IN (...)` ignores
/// it, and the inserts ignore duplicates.
fn for_list(
    leading: &[Value],
    list: &[BlobId],
    statement: &impl Fn(&[String]) -> String,
) -> (String, Vec<Value>) {
    let first = leading.len() + 1;
    let placeholders: Vec<String> = (first..first + shape_len(list.len()))
        .map(|index| format!("?{index}"))
        .collect();
    let mut values = leading.to_vec();
    values.extend(padded_blob_keys(list));
    (statement(&placeholders), values)
}

/// Runs `statement` over `blobs`, by lists (see [`for_list`]). Returns how
/// many rows changed.
pub(crate) async fn execute_by_blob_lists(
    connection: &Connection,
    leading: &[Value],
    blobs: &[BlobId],
    statement: impl Fn(&[String]) -> String + Send,
) -> Result<u64, CatalogError> {
    let mut changed = 0;
    for list in blobs.chunks(MAX_FILES_PER_OPERATION) {
        let (sql, values) = for_list(leading, list, &statement);
        changed += connection
            .prepare_cached(&sql)
            .await?
            .execute(params_from_iter(values))
            .await?;
    }
    Ok(changed)
}

/// The blobs `statement` selects (its first column) over `blobs`, by lists
/// (see [`for_list`]): each once, in no order.
async fn query_by_blob_lists(
    connection: &Connection,
    leading: &[Value],
    blobs: &[BlobId],
    statement: impl Fn(&[String]) -> String + Send,
) -> Result<HashSet<BlobId>, CatalogError> {
    let mut found = HashSet::new();
    for list in blobs.chunks(MAX_FILES_PER_OPERATION) {
        let (sql, values) = for_list(leading, list, &statement);
        let mut rows = connection
            .prepare_cached(&sql)
            .await?
            .query(params_from_iter(values))
            .await?;
        while let Some(row) = rows.next().await? {
            let blob: String = row.get(0)?;
            found.insert(BlobId::parse_text(&blob).map_err(invalid_id)?);
        }
    }
    Ok(found)
}

/// `IN (...)` of the placeholders.
pub(crate) fn in_list(placeholders: &[String]) -> String {
    placeholders.join(", ")
}

/// `VALUES` rows of one placeholder each.
pub(crate) fn value_rows(placeholders: &[String]) -> String {
    placeholders
        .iter()
        .map(|placeholder| format!("({placeholder})"))
        .collect::<Vec<_>>()
        .join(", ")
}

/// Mark the tracks of `blobs` as on this device or not, where they are not
/// already. Returns how many tracks changed.
pub(crate) async fn set_on_device(
    connection: &Connection,
    blobs: &[BlobId],
    on_device: bool,
) -> Result<u64, CatalogError> {
    execute_by_blob_lists(
        connection,
        &[Value::Integer(on_device.into())],
        blobs,
        |list| {
            format!(
                "UPDATE tracks SET on_device = ?1 WHERE on_device <> ?1 AND blob_id IN ({})",
                in_list(list)
            )
        },
    )
    .await
}

/// The audio files of the tracks on this device.
pub(crate) async fn on_device(connection: &Connection) -> Result<HashSet<BlobId>, CatalogError> {
    let mut rows = connection
        .query(
            "SELECT DISTINCT blob_id FROM tracks WHERE on_device = 1",
            (),
        )
        .await?;
    let mut blobs = HashSet::new();
    while let Some(row) = rows.next().await? {
        blobs.insert(BlobId::parse_text(&row.get::<String>(0)?).map_err(invalid_id)?);
    }
    Ok(blobs)
}

/// Of `blobs`, the audio files of tracks that `device` has not reported
/// having.
pub(crate) async fn unreported_among(
    connection: &Connection,
    device: DeviceId,
    blobs: &[BlobId],
) -> Result<HashSet<BlobId>, CatalogError> {
    query_by_blob_lists(
        connection,
        &[Value::Integer(device_to_sql(device))],
        blobs,
        |list| {
            format!(
                "SELECT DISTINCT blob_id FROM tracks
                 WHERE blob_id IN ({}) AND NOT EXISTS (
                     SELECT 1 FROM remote_storage
                     WHERE remote_storage.blob_id = tracks.blob_id AND remote_storage.device = ?1)",
                in_list(list)
            )
        },
    )
    .await
}

/// Of `blobs`, those `device` reported having, whether a track uses them or
/// not (their tracks may be deleted already).
pub(crate) async fn reported_among(
    connection: &Connection,
    device: DeviceId,
    blobs: &[BlobId],
) -> Result<HashSet<BlobId>, CatalogError> {
    query_by_blob_lists(
        connection,
        &[Value::Integer(device_to_sql(device))],
        blobs,
        |list| {
            format!(
                "SELECT blob_id FROM remote_storage WHERE device = ?1 AND blob_id IN ({})",
                in_list(list)
            )
        },
    )
    .await
}

fn kept_blobs(wanted: &TrackFilter) -> Result<query_sql::SqlQuery, CatalogError> {
    query_sql::tracks_where("SELECT tracks.blob_id FROM tracks", wanted, &[])
}

/// `CollectionFiles` from the columns `FILES_COLUMNS`, from `first` on. Sums
/// over no row are NULL.
fn files_from(row: &turso::Row, first: usize) -> Result<CollectionFiles, CatalogError> {
    Ok(CollectionFiles {
        tracks: count(row, first)?,
        local: count(row, first + 1)?,
        downloading: count(row, first + 2)?,
        pending: count(row, first + 3)?,
        bytes: bytes(row, first + 4)?,
        local_bytes: bytes(row, first + 5)?,
    })
}

fn count(row: &turso::Row, column: usize) -> Result<u32, CatalogError> {
    let value: Option<i64> = row.get(column)?;
    Ok(u32::try_from(value.unwrap_or(0).max(0)).unwrap_or(u32::MAX))
}

fn bytes(row: &turso::Row, column: usize) -> Result<u64, CatalogError> {
    let value: Option<i64> = row.get(column)?;
    Ok(value.unwrap_or(0).max(0) as u64)
}

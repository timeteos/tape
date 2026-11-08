use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use libsql::{Builder, Connection, params, params_from_iter};
use tape_core::ops::{
    self, Author, Clock, DeviceId, DeviceKey, DiscoverySecret, NewTrack, Operation, OperationKind,
    Readiness, Timestamp, TrackField, TrackValue, readiness,
};
use tape_core::{
    Album, AlbumGroup, AlbumGroupQuery, AlbumId, AlbumQuery, Artist, ArtistId, ArtistQuery, BlobId,
    TagId, TagQuery, TrackFilter, TrackId, TrackQuery,
};
use tokio::sync::{Mutex, broadcast};

use crate::types::{
    CatalogConfig, CatalogTrackRow, Device, LibraryInfo, Tag, TagUsage, Track, TrackFile,
};
use crate::util::{append_limit_offset, create_parent_dir, i64_to_u32, now_ms, option_id};
use crate::{CatalogError, log, projection, query_sql, schema};

/// One library: its operation log and the tables projected from it.
#[derive(Clone)]
pub struct Catalog {
    pub(crate) inner: Arc<CatalogInner>,
}

/// An operation was applied, written here or received from a peer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CatalogOperationEvent {
    pub operation: Operation,
}

pub(crate) struct CatalogInner {
    device_id: DeviceId,
    pub(crate) connection: Connection,
    db_path: PathBuf,
    /// Writes and appends take this lock: it serializes changes to the log
    /// and holds the author of this device's next operations.
    author: Mutex<Author>,
    events: broadcast::Sender<CatalogOperationEvent>,
}

fn invalid_id(error: ops::ParseIdError) -> CatalogError {
    CatalogError::InvalidInput(error.to_string())
}

fn track_op_id(id: &TrackId) -> Result<ops::TrackId, CatalogError> {
    ops::TrackId::try_from(id).map_err(invalid_id)
}

fn tag_op_id(id: &TagId) -> Result<ops::TagId, CatalogError> {
    ops::TagId::try_from(id).map_err(invalid_id)
}

fn blob_op_id(id: &BlobId) -> Result<ops::BlobId, CatalogError> {
    ops::BlobId::try_from(id).map_err(invalid_id)
}

impl Catalog {
    /// Open an existing catalog. It keeps the device id it was created
    /// with: a device id belongs to one membership of the library
    /// (ADR 0001, "Device id").
    pub async fn open(db_path: impl Into<PathBuf>) -> Result<Self, CatalogError> {
        let db_path = db_path.into();
        if !db_path.exists() && db_path != Path::new(":memory:") {
            return Err(CatalogError::NotFound(format!(
                "catalog database does not exist: {}",
                db_path.display()
            )));
        }
        let connection = connect(&db_path).await?;
        schema::validate(&connection).await?;
        let mut rows = connection
            .query("SELECT id FROM devices WHERE local = 1", ())
            .await?;
        let row = rows
            .next()
            .await?
            .ok_or_else(|| CatalogError::NotFound("this device's membership".to_owned()))?;
        let device_id = log::device_from_sql(row.get(0)?);
        drop(rows);
        Self::start(db_path, device_id, connection).await
    }

    /// Create a new catalog, whose first operation adds this device's
    /// membership (ADR 0001, `AddDevice`).
    pub async fn create(config: CatalogConfig) -> Result<Self, CatalogError> {
        let membership = OperationKind::AddDevice {
            device: config.device_id,
            key: config.device_key,
            name: config.device_name.clone(),
        };
        let catalog = Self::create_empty(config).await?;
        catalog.write(vec![membership]).await?;
        Ok(catalog)
    }

    /// A catalog without even this device's membership, to replay another
    /// copy's log into (tests). It cannot be opened again.
    #[doc(hidden)]
    pub async fn create_empty(config: CatalogConfig) -> Result<Self, CatalogError> {
        create_parent_dir(&config.db_path)?;
        let connection = connect(&config.db_path).await?;
        schema::initialize(&connection).await?;
        connection
            .execute(
                "INSERT INTO library_info (id, library_id, library_name, created_at_ms) VALUES (1, ?1, ?2, ?3)",
                params![
                    config.library_id.as_str(),
                    config.library_name.as_str(),
                    now_ms() as i64
                ],
            )
            .await?;
        Self::start(config.db_path, config.device_id, connection).await
    }

    async fn start(
        db_path: PathBuf,
        device_id: DeviceId,
        connection: Connection,
    ) -> Result<Self, CatalogError> {
        let author = log::restore_author(&connection, device_id).await?;
        let (events, _) = broadcast::channel(256);
        Ok(Self {
            inner: Arc::new(CatalogInner {
                device_id,
                connection,
                db_path,
                author: Mutex::new(author),
                events,
            }),
        })
    }

    /// The database connection, for tests that inspect tables directly.
    #[doc(hidden)]
    pub fn connection_for_tests(&self) -> &Connection {
        &self.inner.connection
    }

    pub fn subscribe_operations(&self) -> broadcast::Receiver<CatalogOperationEvent> {
        self.inner.events.subscribe()
    }

    pub fn device_id(&self) -> DeviceId {
        self.inner.device_id
    }

    pub fn db_path(&self) -> &Path {
        &self.inner.db_path
    }

    pub async fn library_info(&self) -> Result<LibraryInfo, CatalogError> {
        let mut rows = self
            .inner
            .connection
            .query(
                "SELECT library_id, library_name, created_at_ms FROM library_info WHERE id = 1",
                (),
            )
            .await?;
        let row = rows
            .next()
            .await?
            .ok_or_else(|| CatalogError::NotFound("library_info row".to_owned()))?;
        Ok(LibraryInfo {
            library_id: row.get(0)?,
            library_name: row.get(1)?,
            created_at_ms: row.get(2)?,
        })
    }

    // ---- The log, as the replication protocol needs it -------------------

    /// The last sequence held from each device.
    pub async fn clock(&self) -> Result<Clock, CatalogError> {
        Ok(self.inner.author.lock().await.applied().clone())
    }

    /// Up to `limit` operations not in `known`, in a causal order, and
    /// whether more remain.
    pub async fn missing_from(
        &self,
        known: &Clock,
        limit: usize,
    ) -> Result<(Vec<Operation>, bool), CatalogError> {
        log::missing_from(&self.inner.connection, known, limit).await
    }

    /// Every operation, in appending order.
    pub async fn operations(&self) -> Result<Vec<Operation>, CatalogError> {
        log::all(&self.inner.connection).await
    }

    /// Apply operations received from a peer, in the given order. Each must
    /// be causally ready when its turn comes; duplicates are skipped. All or
    /// nothing. Returns how many were applied.
    pub async fn append(&self, operations: Vec<Operation>) -> Result<usize, CatalogError> {
        let mut author = self.inner.author.lock().await;
        let mut next = author.clone();
        let tx = self.inner.connection.transaction().await?;
        let mut applied = Vec::new();
        for operation in operations {
            match readiness(next.applied(), &operation) {
                Readiness::Duplicate => continue,
                Readiness::Missing => return Err(CatalogError::NotReady(operation.id)),
                Readiness::Invalid(error) => {
                    return Err(CatalogError::InvalidOperation(operation.id, error));
                }
                Readiness::Ready => {}
            }
            projection::apply(&tx, &operation, self.inner.device_id).await?;
            log::insert(&tx, &operation).await?;
            next.observe(&operation);
            applied.push(operation);
        }
        tx.commit().await?;
        *author = next;
        drop(author);
        let count = applied.len();
        self.publish(applied);
        Ok(count)
    }

    // ---- Writing ----------------------------------------------------------

    /// User actions, written as operations of this device at the current
    /// time and applied in one transaction.
    pub async fn write(&self, kinds: Vec<OperationKind>) -> Result<Vec<Operation>, CatalogError> {
        self.write_at(Timestamp(now_ms()), kinds).await
    }

    /// [`Catalog::write`] at a given wall-clock time (tests).
    pub async fn write_at(
        &self,
        wall: Timestamp,
        kinds: Vec<OperationKind>,
    ) -> Result<Vec<Operation>, CatalogError> {
        if kinds.is_empty() {
            return Ok(Vec::new());
        }
        let mut author = self.inner.author.lock().await;
        self.write_locked(&mut author, wall, kinds).await
    }

    /// [`Catalog::write_at`] with the author already locked, which keeps
    /// out every other write and every received operation: what the caller
    /// read under the lock is still true.
    async fn write_locked(
        &self,
        author: &mut Author,
        wall: Timestamp,
        kinds: Vec<OperationKind>,
    ) -> Result<Vec<Operation>, CatalogError> {
        let mut next = author.clone();
        let tx = self.inner.connection.transaction().await?;
        let mut written = Vec::new();
        for kind in kinds {
            self.write_one(&tx, &mut next, wall, kind, &mut written)
                .await?;
        }
        tx.commit().await?;
        *author = next;
        self.publish(written.clone());
        Ok(written)
    }

    /// One operation of `next` (after the `Observed` it may need), checked,
    /// applied and logged in `tx`, appended to `written`.
    async fn write_one(
        &self,
        tx: &libsql::Transaction,
        next: &mut Author,
        wall: Timestamp,
        kind: OperationKind,
        written: &mut Vec<Operation>,
    ) -> Result<(), CatalogError> {
        for operation in next.write(wall, kind).map_err(CatalogError::Write)? {
            operation
                .validate()
                .map_err(|error| CatalogError::InvalidOperation(operation.id, error))?;
            check_live_targets(tx, &operation).await?;
            projection::apply(tx, &operation, self.inner.device_id).await?;
            log::insert(tx, &operation).await?;
            written.push(operation);
        }
        Ok(())
    }

    fn publish(&self, operations: Vec<Operation>) {
        for operation in operations {
            // Nobody listening is fine.
            let _ = self.inner.events.send(CatalogOperationEvent { operation });
        }
    }

    /// Ids of the user operations among `written` (skipping `Observed`).
    fn created_ids(written: &[Operation]) -> impl Iterator<Item = ops::OpId> + '_ {
        written
            .iter()
            .filter(|operation| !matches!(operation.kind, OperationKind::Observed { .. }))
            .map(|operation| operation.id)
    }

    pub async fn register_tracks(
        &self,
        tracks: Vec<NewTrack>,
    ) -> Result<Vec<TrackId>, CatalogError> {
        let written = self
            .write(
                tracks
                    .into_iter()
                    .map(OperationKind::RegisterTrack)
                    .collect(),
            )
            .await?;
        Ok(Self::created_ids(&written)
            .map(|id| TrackId::from(ops::TrackId(id)))
            .collect())
    }

    /// Imported tracks and their covers, in one transaction: a track is
    /// never written without the cover it was imported with (ADR 0006).
    pub async fn register_tracks_with_covers(
        &self,
        tracks: Vec<(NewTrack, Option<(BlobId, u64)>)>,
    ) -> Result<Vec<TrackId>, CatalogError> {
        if tracks.is_empty() {
            return Ok(Vec::new());
        }
        let wall = Timestamp(now_ms());
        let mut author = self.inner.author.lock().await;
        let mut next = author.clone();
        let tx = self.inner.connection.transaction().await?;
        let mut written = Vec::new();
        let mut ids = Vec::with_capacity(tracks.len());
        for (track, cover) in tracks {
            let cover = cover
                .map(|(blob, size)| blob_op_id(&blob).map(|blob| (blob, size)))
                .transpose()?;
            let start = written.len();
            self.write_one(
                &tx,
                &mut next,
                wall,
                OperationKind::RegisterTrack(track),
                &mut written,
            )
            .await?;
            let id = ops::TrackId(
                Self::created_ids(&written[start..])
                    .last()
                    .expect("a track was written"),
            );
            ids.push(TrackId::from(id));
            if let Some((blob, size)) = cover {
                self.write_one(
                    &tx,
                    &mut next,
                    wall,
                    OperationKind::SetTrackField {
                        track: id,
                        value: TrackValue::Cover { blob, size },
                    },
                    &mut written,
                )
                .await?;
            }
        }
        tx.commit().await?;
        *author = next;
        self.publish(written);
        Ok(ids)
    }

    pub async fn set_cover_arts(
        &self,
        covers: Vec<(TrackId, BlobId, u64)>,
    ) -> Result<(), CatalogError> {
        let mut kinds = Vec::with_capacity(covers.len());
        for (track, blob, size) in covers {
            kinds.push(OperationKind::SetTrackField {
                track: track_op_id(&track)?,
                value: TrackValue::Cover {
                    blob: blob_op_id(&blob)?,
                    size,
                },
            });
        }
        self.write(kinds).await.map(drop)
    }

    pub async fn set_track_field(
        &self,
        track: &TrackId,
        value: TrackValue,
    ) -> Result<(), CatalogError> {
        let track = track_op_id(track)?;
        self.write(vec![OperationKind::SetTrackField { track, value }])
            .await
            .map(drop)
    }

    pub async fn clear_track_field(
        &self,
        track: &TrackId,
        field: TrackField,
    ) -> Result<(), CatalogError> {
        let track = track_op_id(track)?;
        self.write(vec![OperationKind::ClearTrackField { track, field }])
            .await
            .map(drop)
    }

    pub async fn delete_track(&self, track: &TrackId) -> Result<(), CatalogError> {
        let track = track_op_id(track)?;
        self.write(vec![OperationKind::DeleteTrack { track }])
            .await
            .map(drop)
    }

    /// This device reports having the audio files `blobs`, in one write.
    pub async fn acquired_files(&self, blobs: Vec<BlobId>) -> Result<(), CatalogError> {
        if blobs.is_empty() {
            return Ok(());
        }
        let mut kinds = Vec::with_capacity(blobs.len());
        for blob in &blobs {
            kinds.push(OperationKind::AcquiredFile {
                blob: blob_op_id(blob)?,
            });
        }
        self.write(kinds).await.map(drop)
    }

    /// This device no longer has the audio file `blob`.
    pub async fn released_file(&self, blob: &BlobId) -> Result<(), CatalogError> {
        let blob = blob_op_id(blob)?;
        self.write(vec![OperationKind::ReleasedFile { blob }])
            .await
            .map(drop)
    }

    /// Blobs of tracks this device has not reported having.
    pub async fn unreported_blobs(&self) -> Result<Vec<BlobId>, CatalogError> {
        let mut rows = self
            .inner
            .connection
            .query(
                "SELECT DISTINCT blob_id FROM tracks WHERE availability = 'remote' ORDER BY blob_id",
                (),
            )
            .await?;
        let mut blobs = Vec::new();
        while let Some(row) = rows.next().await? {
            blobs.push(BlobId(row.get(0)?));
        }
        Ok(blobs)
    }

    /// Of `blobs`, those of tracks this device has not reported having.
    pub async fn unreported_among(&self, blobs: &[BlobId]) -> Result<Vec<BlobId>, CatalogError> {
        let mut unreported = Vec::new();
        for chunk in blobs.chunks(400) {
            let placeholders = vec!["?"; chunk.len()].join(", ");
            let sql = format!(
                "SELECT DISTINCT blob_id FROM tracks \
                 WHERE availability = 'remote' AND blob_id IN ({placeholders}) ORDER BY blob_id"
            );
            let ids: Vec<String> = chunk.iter().map(|blob| blob.0.clone()).collect();
            let mut rows = self
                .inner
                .connection
                .query(&sql, params_from_iter(ids))
                .await?;
            while let Some(row) = rows.next().await? {
                unreported.push(BlobId(row.get(0)?));
            }
        }
        Ok(unreported)
    }

    /// The members that reported having `blob`.
    pub async fn file_holders(&self, blob: &BlobId) -> Result<Vec<Device>, CatalogError> {
        let mut holders = self.file_holders_among(std::slice::from_ref(blob)).await?;
        Ok(holders.remove(blob).unwrap_or_default())
    }

    /// The members that reported having each of `blobs`, by blob. A blob
    /// nobody reported is absent.
    pub async fn file_holders_among(
        &self,
        blobs: &[BlobId],
    ) -> Result<HashMap<BlobId, Vec<Device>>, CatalogError> {
        let mut holders: HashMap<BlobId, Vec<Device>> = HashMap::new();
        for chunk in blobs.chunks(400) {
            let placeholders = vec!["?"; chunk.len()].join(", ");
            let sql = format!(
                "SELECT devices.id, devices.key, devices.name, remote_storage.blob_id \
                 FROM remote_storage JOIN devices ON devices.id = remote_storage.device \
                 WHERE remote_storage.blob_id IN ({placeholders}) AND devices.removed = 0 \
                 ORDER BY devices.name COLLATE NOCASE, devices.id"
            );
            let ids: Vec<String> = chunk.iter().map(|blob| blob.0.clone()).collect();
            let mut rows = self
                .inner
                .connection
                .query(&sql, params_from_iter(ids))
                .await?;
            while let Some(row) = rows.next().await? {
                let blob = BlobId(row.get(3)?);
                holders
                    .entry(blob)
                    .or_default()
                    .push(device_from_row(&row)?);
            }
        }
        Ok(holders)
    }

    pub async fn record_listen(&self, track: &TrackId, count: u32) -> Result<(), CatalogError> {
        let track = track_op_id(track)?;
        self.write(vec![OperationKind::RecordListen { track, count }])
            .await
            .map(drop)
    }

    pub async fn record_listening_time(
        &self,
        track: &TrackId,
        seconds: u32,
    ) -> Result<(), CatalogError> {
        let track = track_op_id(track)?;
        self.write(vec![OperationKind::RecordListeningTime { track, seconds }])
            .await
            .map(drop)
    }

    pub async fn create_tag(&self, name: impl Into<String>) -> Result<TagId, CatalogError> {
        let written = self
            .write(vec![OperationKind::RegisterTag { name: name.into() }])
            .await?;
        Self::created_ids(&written)
            .map(|id| TagId::from(ops::TagId(id)))
            .next()
            .ok_or_else(|| CatalogError::Database("tag was not written".to_owned()))
    }

    pub async fn rename_tag(
        &self,
        tag: &TagId,
        name: impl Into<String>,
    ) -> Result<(), CatalogError> {
        let tag = tag_op_id(tag)?;
        self.write(vec![OperationKind::RenameTag {
            tag,
            name: name.into(),
        }])
        .await
        .map(drop)
    }

    pub async fn delete_tag(&self, tag: &TagId) -> Result<(), CatalogError> {
        let tag = tag_op_id(tag)?;
        self.write(vec![OperationKind::DeleteTag { tag }])
            .await
            .map(drop)
    }

    pub async fn add_tag_to_tracks(
        &self,
        tag: &TagId,
        tracks: &[TrackId],
    ) -> Result<(), CatalogError> {
        let tag = tag_op_id(tag)?;
        let mut kinds = Vec::with_capacity(tracks.len());
        for track in tracks {
            kinds.push(OperationKind::AddTagToTrack {
                track: track_op_id(track)?,
                tag,
            });
        }
        self.write(kinds).await.map(drop)
    }

    pub async fn remove_tag_from_track(
        &self,
        tag: &TagId,
        track: &TrackId,
    ) -> Result<(), CatalogError> {
        let kind = OperationKind::RemoveTagFromTrack {
            track: track_op_id(track)?,
            tag: tag_op_id(tag)?,
        };
        self.write(vec![kind]).await.map(drop)
    }

    /// Empty the projected tables and replay the whole log into them (ADR
    /// 0001, section 1). Used after schema changes; tests check that it
    /// gives the same tables as applying operations one by one.
    pub async fn rebuild(&self) -> Result<(), CatalogError> {
        let _author = self.inner.author.lock().await;
        let tx = self.inner.connection.transaction().await?;
        for table in schema::PROJECTION_TABLES {
            tx.execute(&format!("DELETE FROM {table}"), ()).await?;
        }
        for operation in log::all(&tx).await? {
            projection::apply(&tx, &operation, self.inner.device_id).await?;
        }
        tx.commit().await?;
        Ok(())
    }

    // ---- Reading ----------------------------------------------------------

    pub async fn tracks(&self, query: TrackQuery) -> Result<Vec<Track>, CatalogError> {
        let query = query_sql::tracks_query(query)?;
        let connection = &self.inner.connection;
        let mut rows = connection
            .query(&query.sql, params_from_iter(query.params))
            .await?;
        let mut tracks = Vec::new();
        while let Some(row) = rows.next().await? {
            tracks.push(Track {
                id: TrackId(row.get(0)?),
                blob_id: BlobId(row.get(1)?),
                size_bytes: row.get::<i64>(2)? as u64,
                duration_seconds: row.get::<Option<i64>>(3)?.map(|value| value as u32),
                title: row.get(4)?,
                artist_id: ArtistId(row.get(5)?),
                artist: row.get(6)?,
                album_id: option_id(row.get::<Option<String>>(7)?),
                album: row.get(8)?,
                album_artist: row.get(9)?,
                track_number: row.get::<Option<i64>>(10)?.map(|value| value as u32),
                disc_number: row.get::<Option<i64>>(11)?.map(|value| value as u32),
                year: row.get::<Option<i64>>(12)?.map(|value| value as u32),
                cover_art: option_id(row.get::<Option<String>>(13)?),
                cover_art_size_bytes: row.get::<Option<i64>>(14)?.map(|value| value as u64),
                listen_count: row.get::<i64>(15)? as u64,
                listening_seconds: row.get::<i64>(16)? as u64,
                tags: Vec::new(),
            });
        }
        drop(rows);
        let tags = track_tags(connection, tracks.iter().map(|track| &track.id)).await?;
        for track in &mut tracks {
            track.tags = tags
                .iter()
                .filter(|(id, _)| *id == track.id)
                .map(|(_, tag)| tag.clone())
                .collect();
        }
        Ok(tracks)
    }

    pub async fn track(&self, id: &TrackId) -> Result<Option<Track>, CatalogError> {
        let query = TrackQuery::new()
            .filter(TrackFilter::id(id.clone()))
            .limit(1);
        Ok(self.tracks(query).await?.into_iter().next())
    }

    /// Live tracks whose audio is this blob.
    pub async fn tracks_with_blob(&self, blob: &BlobId) -> Result<Vec<TrackId>, CatalogError> {
        let mut rows = self
            .inner
            .connection
            .query(
                "SELECT id FROM tracks WHERE blob_id = ?1 ORDER BY id",
                [blob.0.as_str()],
            )
            .await?;
        let mut ids = Vec::new();
        while let Some(row) = rows.next().await? {
            ids.push(TrackId(row.get(0)?));
        }
        Ok(ids)
    }

    pub async fn track_view_rows(
        &self,
        query: TrackQuery,
    ) -> Result<Vec<CatalogTrackRow>, CatalogError> {
        let query = query_sql::track_view_rows_query(query)?;
        let connection = &self.inner.connection;
        let mut rows = connection
            .query(&query.sql, params_from_iter(query.params))
            .await?;
        let mut tracks = Vec::new();
        while let Some(row) = rows.next().await? {
            tracks.push(CatalogTrackRow {
                track_id: TrackId(row.get(0)?),
                blob_id: option_id(row.get::<Option<String>>(1)?),
                blob_size_bytes: row.get::<Option<i64>>(2)?.map(|value| value as u64),
                title: row.get(3)?,
                artist_id: option_id(row.get::<Option<String>>(4)?),
                artist_name: row.get(5)?,
                album_id: option_id(row.get::<Option<String>>(6)?),
                album_title: row.get(7)?,
                tag_ids: Vec::new(),
                artwork_blob_id: option_id(row.get::<Option<String>>(8)?),
                artwork_size_bytes: row.get::<Option<i64>>(9)?.map(|value| value as u64),
                duration_seconds: row
                    .get::<Option<i64>>(10)?
                    .map(|value| i64_to_u32(value, "duration"))
                    .transpose()?,
            });
        }
        drop(rows);
        let tags = track_tags(connection, tracks.iter().map(|track| &track.track_id)).await?;
        for track in &mut tracks {
            track.tag_ids = tags
                .iter()
                .filter(|(id, _)| *id == track.track_id)
                .map(|(_, tag)| tag.clone())
                .collect();
        }
        Ok(tracks)
    }

    pub async fn count_tracks(&self, filter: TrackFilter) -> Result<usize, CatalogError> {
        self.count(query_sql::track_count_query(filter)?).await
    }

    /// The number of album groups `album_groups` lists for this track
    /// filter, without pagination.
    pub async fn count_album_groups(&self, filter: &TrackFilter) -> Result<usize, CatalogError> {
        self.count(query_sql::album_group_count_query(filter)?)
            .await
    }

    /// The audio file and length of every track matching `filter`, for
    /// totals over a listing.
    pub async fn track_files(&self, filter: &TrackFilter) -> Result<Vec<TrackFile>, CatalogError> {
        self.query_track_files(query_sql::track_files_query(filter, false)?)
            .await
    }

    /// The same, for the tracks of the album groups `album_groups` lists
    /// with this filter: tracks without an album are left out.
    pub async fn album_track_files(
        &self,
        filter: &TrackFilter,
    ) -> Result<Vec<TrackFile>, CatalogError> {
        self.query_track_files(query_sql::track_files_query(filter, true)?)
            .await
    }

    async fn query_track_files(
        &self,
        query: query_sql::SqlQuery,
    ) -> Result<Vec<TrackFile>, CatalogError> {
        let mut rows = self
            .inner
            .connection
            .query(&query.sql, params_from_iter(query.params))
            .await?;
        let mut files = Vec::new();
        while let Some(row) = rows.next().await? {
            files.push(TrackFile {
                blob_id: option_id(row.get::<Option<String>>(0)?),
                size_bytes: row.get::<i64>(1)?.max(0) as u64,
                duration_seconds: row
                    .get::<Option<i64>>(2)?
                    .map(|value| i64_to_u32(value, "duration"))
                    .transpose()?,
            });
        }
        Ok(files)
    }

    /// The number of artists `artists` lists with `local_only`, without
    /// pagination.
    pub async fn count_artists(&self, local_only: bool) -> Result<usize, CatalogError> {
        let mut sql = String::from("SELECT COUNT(*) FROM artists");
        if local_only {
            sql.push_str(" WHERE ");
            sql.push_str(query_sql::local_artists_condition());
        }
        self.count(query_sql::SqlQuery {
            sql,
            params: Vec::new(),
        })
        .await
    }

    /// Runs a `SELECT COUNT(...)` query.
    async fn count(&self, query: query_sql::SqlQuery) -> Result<usize, CatalogError> {
        let mut rows = self
            .inner
            .connection
            .query(&query.sql, params_from_iter(query.params))
            .await?;
        let Some(row) = rows.next().await? else {
            return Ok(0);
        };
        let count: i64 = row.get(0)?;
        Ok(count.max(0) as usize)
    }

    pub async fn albums(&self, query: AlbumQuery) -> Result<Vec<Album>, CatalogError> {
        let mut sql = String::from(
            "SELECT id, title, artist_id, year, cover_art_blob_id FROM albums ORDER BY title COLLATE NOCASE ASC, id ASC",
        );
        let mut values = Vec::new();
        append_limit_offset(&mut sql, &mut values, query.limit, query.offset);
        let mut rows = self
            .inner
            .connection
            .query(&sql, params_from_iter(values))
            .await?;
        let mut albums = Vec::new();
        while let Some(row) = rows.next().await? {
            albums.push(Album {
                id: AlbumId(row.get(0)?),
                title: row.get(1)?,
                artist_id: option_id(row.get::<Option<String>>(2)?),
                year: row.get::<Option<i64>>(3)?.map(|year| year as i32),
                cover_art: option_id(row.get::<Option<String>>(4)?),
            });
        }
        Ok(albums)
    }

    pub async fn album_groups(
        &self,
        query: AlbumGroupQuery,
    ) -> Result<Vec<AlbumGroup>, CatalogError> {
        let sql = query_sql::album_groups_query(
            &query.track_filter,
            &query.sort,
            query.limit,
            query.offset,
        )?;
        let mut rows = self
            .inner
            .connection
            .query(&sql.sql, params_from_iter(sql.params))
            .await?;
        let mut groups = Vec::new();
        while let Some(row) = rows.next().await? {
            let duration: Option<i64> = row.get(7)?;
            groups.push(AlbumGroup {
                album_id: option_id(row.get::<Option<String>>(0)?),
                title: row.get(1)?,
                artist_id: option_id(row.get::<Option<String>>(2)?),
                artist_name: row.get(3)?,
                year: row.get::<Option<i64>>(4)?.map(|year| year as i32),
                cover_art: option_id(row.get::<Option<String>>(5)?),
                track_count: i64_to_u32(row.get(6)?, "track_count")?,
                total_duration_seconds: duration
                    .map(|value| i64_to_u32(value, "duration"))
                    .transpose()?,
            });
        }
        Ok(groups)
    }

    pub async fn artists(&self, query: ArtistQuery) -> Result<Vec<Artist>, CatalogError> {
        let mut sql = String::from("SELECT id, name, sort_name FROM artists");
        if query.local_only {
            sql.push_str(" WHERE ");
            sql.push_str(query_sql::local_artists_condition());
        }
        sql.push_str(" ORDER BY sort_name ASC, id ASC");
        let mut values = Vec::new();
        append_limit_offset(&mut sql, &mut values, query.limit, query.offset);
        let mut rows = self
            .inner
            .connection
            .query(&sql, params_from_iter(values))
            .await?;
        let mut artists = Vec::new();
        while let Some(row) = rows.next().await? {
            artists.push(Artist {
                id: ArtistId(row.get(0)?),
                name: row.get(1)?,
                sort_name: row.get(2)?,
            });
        }
        Ok(artists)
    }

    pub async fn tags(&self, query: TagQuery) -> Result<Vec<Tag>, CatalogError> {
        Ok(self
            .tag_usage(query)
            .await?
            .into_iter()
            .map(|usage| usage.tag)
            .collect())
    }

    // ---- Members ----------------------------------------------------------

    /// Make a device a member of the library under `device`, a device id
    /// drawn for this membership (pairing, or this device when it creates
    /// the library). A membership the same key already has under another id
    /// is removed in the same write: the device was paired again
    /// (ADR 0001, `AddDevice`). Ignored if `device` was removed.
    pub async fn add_device(
        &self,
        device: DeviceId,
        key: DeviceKey,
        name: impl Into<String>,
    ) -> Result<(), CatalogError> {
        let mut author = self.inner.author.lock().await;
        let mut kinds: Vec<OperationKind> = self
            .devices()
            .await?
            .into_iter()
            .filter(|member| member.key == key && member.id != device)
            .map(|member| OperationKind::RemoveDevice { device: member.id })
            .collect();
        kinds.push(OperationKind::AddDevice {
            device,
            key,
            name: name.into(),
        });
        self.write_locked(&mut author, Timestamp(now_ms()), kinds)
            .await
            .map(drop)
    }

    pub async fn rename_device(
        &self,
        device: DeviceId,
        name: impl Into<String>,
    ) -> Result<(), CatalogError> {
        self.write(vec![OperationKind::RenameDevice {
            device,
            name: name.into(),
        }])
        .await
        .map(drop)
    }

    /// This membership ends, for good: the device may no longer sync this
    /// library, unless it is paired again (under a new id). The discovery
    /// secret is replaced in the same write, so that the removed device no
    /// longer recognizes the members on a network; `new_secret` must be
    /// freshly drawn.
    pub async fn remove_device(
        &self,
        device: DeviceId,
        new_secret: DiscoverySecret,
    ) -> Result<(), CatalogError> {
        self.write(vec![
            OperationKind::RemoveDevice { device },
            OperationKind::SetDiscoverySecret { secret: new_secret },
        ])
        .await
        .map(drop)
    }

    /// Replace the library's discovery secret (freshly drawn), as when the
    /// library is created.
    pub async fn set_discovery_secret(&self, secret: DiscoverySecret) -> Result<(), CatalogError> {
        self.write(vec![OperationKind::SetDiscoverySecret { secret }])
            .await
            .map(drop)
    }

    /// The library's discovery secret, if one was set.
    pub async fn discovery_secret(&self) -> Result<Option<DiscoverySecret>, CatalogError> {
        let mut rows = self
            .inner
            .connection
            .query("SELECT secret FROM discovery_secret WHERE id = 1", ())
            .await?;
        let Some(row) = rows.next().await? else {
            return Ok(None);
        };
        let secret: Vec<u8> = row.get(0)?;
        let secret = <[u8; 32]>::try_from(secret.as_slice())
            .map_err(|_| CatalogError::Database("discovery secret of the wrong size".to_owned()))?;
        Ok(Some(DiscoverySecret(secret)))
    }

    /// The members of the library, by name.
    pub async fn devices(&self) -> Result<Vec<Device>, CatalogError> {
        let mut rows = self
            .inner
            .connection
            .query(
                "SELECT id, key, name FROM devices WHERE removed = 0 ORDER BY name COLLATE NOCASE, id",
                (),
            )
            .await?;
        let mut devices = Vec::new();
        while let Some(row) = rows.next().await? {
            devices.push(device_from_row(&row)?);
        }
        Ok(devices)
    }

    pub async fn list_tags(&self) -> Result<Vec<Tag>, CatalogError> {
        self.tags(TagQuery::new()).await
    }

    pub async fn tag(&self, id: &TagId) -> Result<Option<Tag>, CatalogError> {
        let mut rows = self
            .inner
            .connection
            .query(
                "SELECT id, name, display_name FROM tags WHERE id = ?1",
                [id.0.as_str()],
            )
            .await?;
        let Some(row) = rows.next().await? else {
            return Ok(None);
        };
        Ok(Some(Tag {
            id: TagId(row.get(0)?),
            name: row.get(1)?,
            display_name: row.get(2)?,
        }))
    }

    /// Tags, most recently used first, with how many tracks carry each.
    pub async fn tag_usage(&self, query: TagQuery) -> Result<Vec<TagUsage>, CatalogError> {
        let mut sql = String::from(
            r#"SELECT tags.id, tags.name, tags.display_name, tags.last_used,
                      (SELECT COUNT(*) FROM track_tags WHERE track_tags.tag_id = tags.id)
               FROM tags
               ORDER BY tags.last_used DESC, tags.display_name COLLATE NOCASE ASC, tags.id ASC"#,
        );
        let mut values = Vec::new();
        append_limit_offset(&mut sql, &mut values, query.limit, query.offset);
        let mut rows = self
            .inner
            .connection
            .query(&sql, params_from_iter(values))
            .await?;
        let mut tags = Vec::new();
        while let Some(row) = rows.next().await? {
            tags.push(TagUsage {
                tag: Tag {
                    id: TagId(row.get(0)?),
                    name: row.get(1)?,
                    display_name: row.get(2)?,
                },
                last_used: row.get::<i64>(3)?.max(0) as u64,
                track_count: i64_to_u32(row.get(4)?, "track_count")?,
            });
        }
        Ok(tags)
    }
}

/// A device from the columns `id, key, name`.
fn device_from_row(row: &libsql::Row) -> Result<Device, CatalogError> {
    let key: Vec<u8> = row.get(1)?;
    let key = <[u8; 33]>::try_from(key.as_slice())
        .map_err(|_| CatalogError::Database("device key of the wrong size".to_owned()))?;
    Ok(Device {
        id: log::device_from_sql(row.get(0)?),
        key: DeviceKey(key),
        name: row.get(2)?,
    })
}

async fn connect(path: &Path) -> Result<Connection, CatalogError> {
    let database = Builder::new_local(path).build().await?;
    Ok(database.connect()?)
}

/// A local user action may only target a live track, tag or device.
async fn check_live_targets(
    connection: &Connection,
    operation: &Operation,
) -> Result<(), CatalogError> {
    if let OperationKind::RenameDevice { device, .. } | OperationKind::RemoveDevice { device } =
        &operation.kind
    {
        let mut rows = connection
            .query(
                "SELECT 1 FROM devices WHERE id = ?1 AND removed = 0",
                [log::device_to_sql(*device)],
            )
            .await?;
        if rows.next().await?.is_none() {
            return Err(CatalogError::NotFound(format!("device {device}")));
        }
    }
    let (track, tag) = match &operation.kind {
        OperationKind::SetTrackField { track, .. }
        | OperationKind::ClearTrackField { track, .. }
        | OperationKind::DeleteTrack { track }
        | OperationKind::RecordListen { track, .. }
        | OperationKind::RecordListeningTime { track, .. } => (Some(*track), None),
        OperationKind::RenameTag { tag, .. } | OperationKind::DeleteTag { tag } => {
            (None, Some(*tag))
        }
        OperationKind::AddTagToTrack { track, tag }
        | OperationKind::RemoveTagFromTrack { track, tag } => (Some(*track), Some(*tag)),
        OperationKind::Observed { .. }
        | OperationKind::RegisterTrack(_)
        | OperationKind::RegisterTag { .. }
        | OperationKind::AddDevice { .. }
        | OperationKind::RenameDevice { .. }
        | OperationKind::RemoveDevice { .. }
        | OperationKind::SetDiscoverySecret { .. }
        | OperationKind::AcquiredFile { .. }
        | OperationKind::ReleasedFile { .. } => (None, None),
    };
    if let Some(track) = track {
        let key = projection::track_key(track);
        let mut rows = connection
            .query("SELECT 1 FROM tracks WHERE id = ?1", [key.as_str()])
            .await?;
        if rows.next().await?.is_none() {
            return Err(CatalogError::NotFound(format!("track {key}")));
        }
    }
    if let Some(tag) = tag {
        let key = projection::tag_key(tag);
        let mut rows = connection
            .query("SELECT 1 FROM tags WHERE id = ?1", [key.as_str()])
            .await?;
        if rows.next().await?.is_none() {
            return Err(CatalogError::NotFound(format!("tag {key}")));
        }
    }
    Ok(())
}

/// `(track, tag)` pairs for these tracks, ordered by tag id.
async fn track_tags<'a>(
    connection: &Connection,
    tracks: impl Iterator<Item = &'a TrackId>,
) -> Result<Vec<(TrackId, TagId)>, CatalogError> {
    let ids: Vec<libsql::Value> = tracks.map(|id| libsql::Value::Text(id.0.clone())).collect();
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let placeholders = vec!["?"; ids.len()].join(", ");
    let sql = format!(
        "SELECT track_id, tag_id FROM track_tags WHERE track_id IN ({placeholders}) ORDER BY tag_id"
    );
    let mut rows = connection.query(&sql, params_from_iter(ids)).await?;
    let mut pairs = Vec::new();
    while let Some(row) = rows.next().await? {
        pairs.push((TrackId(row.get(0)?), TagId(row.get(1)?)));
    }
    Ok(pairs)
}

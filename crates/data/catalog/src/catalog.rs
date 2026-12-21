use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use tape_core::ops::{
    self, ArtistValue, Author, Clock, Cover, DeviceId, DeviceKey, DiscoverySecret,
    MAX_TRACK_ARTISTS, NewTrack, Operation, OperationKind, PlaySource, Readiness, TagValue,
    Timestamp, TrackField, TrackValue, readiness,
};
use tape_core::{
    Album, AlbumGroup, AlbumGroupQuery, AlbumId, AlbumQuery, AlbumSortOrder, Artist, ArtistId,
    ArtistQuery, BlobId, Loudness, Placement, TagId, TagQuery, TrackFilter, TrackId, TrackQuery,
    TrackSortOrder,
};
use tokio::sync::{Mutex, MutexGuard, broadcast, watch};
use turso::{Builder, Connection, params, params_from_iter};

use crate::readers::{BUSY_TIMEOUT, BulkRecovery, Readers, wait_for_bulk_recovery};
use crate::types::{
    ArtistImages, CatalogConfig, CatalogTrackRow, Device, FoundAlbum, FoundArtist, FoundTrack,
    LibraryInfo, ListingTotals, SearchItem, SearchResult, SortValue, Tag, Track,
};
use crate::util::{
    append_limit_offset, create_parent_dir, i64_to_u32, invalid_id, now_ms, option_blob, option_id,
    read_track_artists,
};
use crate::{CatalogError, files, grouping, log, projection, query_sql, schema, search};

/// A snapshot for one selected library member. Counts include each track
/// even when several tracks refer to the same audio file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReportedAvailability {
    pub device: DeviceId,
    pub blobs: HashSet<BlobId>,
    missing: HashSet<BlobId>,
    pub albums: HashMap<AlbumId, u32>,
    pub artists: HashMap<ArtistId, u32>,
}

/// A search keeps hits scoring at least this share of the best hit.
const SEARCH_SCORE_CUT: f64 = 0.5;
/// How many recently clicked search items this device keeps.
const SEARCH_HISTORY_LIMIT: usize = 10;

/// The lowest score kept, the best being `best`. Scores may be negative.
fn score_floor(best: f64) -> f64 {
    best - best.abs() * (1.0 - SEARCH_SCORE_CUT)
}

fn search_item_from_row(kind: &str, id: String) -> Result<SearchItem, CatalogError> {
    match kind {
        "track" => Ok(SearchItem::Track(TrackId(id))),
        "album" => Ok(SearchItem::Album(AlbumId(id))),
        "artist" => Ok(SearchItem::Artist(ArtistId(id))),
        other => Err(CatalogError::Schema(format!(
            "unexpected search item kind {other:?}"
        ))),
    }
}

/// One library: its operation log and the tables projected from it.
#[derive(Clone)]
pub struct Catalog {
    pub(crate) inner: Arc<CatalogInner>,
}

/// Operations committed together, written here or received from a peer, in
/// their order. What they call for is for each listener to tell.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CatalogCommit {
    pub operations: Arc<[Operation]>,
}

pub(crate) struct CatalogInner {
    device_id: DeviceId,
    /// Every write goes through this connection, under `author`.
    pub(crate) connection: Connection,
    /// Every read goes through one of these: they see what is committed,
    /// never the transaction a write has open on `connection`.
    pub(crate) readers: Readers,
    models: toasty::Db,
    db_path: PathBuf,
    /// Writes and appends take this lock: it serializes changes to the log
    /// and holds the author of this device's next operations.
    author: Mutex<Author>,
    /// Set while a finished or cancelled `fill_bulk` is restoring
    /// `synchronous = FULL`, indexes, browsing views, and search.
    bulk_recovery: BulkRecovery,
    events: broadcast::Sender<CatalogCommit>,
}

/// Owns an in-progress bulk fill: if `fill_bulk` is dropped before
/// finalizing, spawns an uncancelled cleanup task on the catalog's runtime
/// and closes the `bulk_recovery` gate synchronously so surviving handles
/// never observe `NORMAL` durability or missing browsing views.
struct BulkFillGuard {
    catalog: Catalog,
    runtime: tokio::runtime::Handle,
    armed: bool,
}

impl Drop for BulkFillGuard {
    fn drop(&mut self) {
        if self.armed {
            self.armed = false;
            let _ = self.catalog.spawn_bulk_finish(&self.runtime);
        }
    }
}

pub(crate) fn track_op_id(id: &TrackId) -> Result<ops::TrackId, CatalogError> {
    ops::TrackId::try_from(id).map_err(invalid_id)
}

fn tag_op_id(id: &TagId) -> Result<ops::TagId, CatalogError> {
    ops::TagId::try_from(id).map_err(invalid_id)
}

/// Zero-based ranks to retain around the rail's evenly spaced ticks.
#[derive(Debug, Clone, Copy)]
pub struct RailSampling {
    pub step: usize,
    pub before: usize,
    /// Includes the tick itself.
    pub after: usize,
    pub tail_start: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RailSample {
    pub index: usize,
    pub id: String,
    pub label: Option<SortValue>,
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
        let bulk_recovery: BulkRecovery = Arc::new(std::sync::Mutex::new(None));
        let (connection, readers, models) = connect(&db_path, Arc::clone(&bulk_recovery)).await?;
        schema::validate(&connection, &models).await?;
        schema::create_local_tables(&connection).await?;
        // An interrupted join may have committed pages before building the
        // derived structures. Finalize them before exposing this catalog.
        if schema::is_bulk(&connection).await? {
            let tx = connection.unchecked_transaction().await?;
            if schema::is_bulk(&tx).await? {
                projection::finish_bulk(&tx).await?;
            }
            tx.commit().await?;
        }
        let device_id = local_device(&connection).await?;
        Self::start(
            db_path,
            device_id,
            connection,
            readers,
            models,
            bulk_recovery,
        )
        .await
    }

    /// Create a new catalog, whose first operation adds this device's
    /// membership (ADR 0001, `AddDevice`).
    pub async fn create(config: CatalogConfig) -> Result<Self, CatalogError> {
        Self::create_initial(config, None).await
    }

    /// The app's creation path: membership and credential commit together.
    pub async fn create_with_secret(
        config: CatalogConfig,
        secret: DiscoverySecret,
    ) -> Result<Self, CatalogError> {
        Self::create_initial(config, Some(secret)).await
    }

    async fn create_initial(
        config: CatalogConfig,
        secret: Option<DiscoverySecret>,
    ) -> Result<Self, CatalogError> {
        let membership = OperationKind::AddDevice {
            device: config.device_id,
            key: config.device_key,
            name: config.device_name.clone(),
        };
        let catalog = Self::create_empty(config).await?;
        let mut operations = vec![membership];
        if let Some(secret) = secret {
            operations.push(OperationKind::InitializeDiscoverySecret { secret });
        }
        catalog.write(operations).await?;
        Ok(catalog)
    }

    /// A catalog without even this device's membership, to replay another
    /// copy's log into (tests). It cannot be opened again.
    #[doc(hidden)]
    pub async fn create_empty(config: CatalogConfig) -> Result<Self, CatalogError> {
        create_parent_dir(&config.db_path)?;
        let bulk_recovery: BulkRecovery = Arc::new(std::sync::Mutex::new(None));
        let (connection, readers, models) =
            connect(&config.db_path, Arc::clone(&bulk_recovery)).await?;
        schema::initialize(&connection, &models).await?;
        schema::LibraryRow::create()
            .id(1)
            .library_id(config.library_id.as_str())
            .library_name(config.library_name.as_str())
            .created_at_ms(now_ms() as i64)
            .exec(&mut models.clone())
            .await?;
        Self::start(
            config.db_path,
            config.device_id,
            connection,
            readers,
            models,
            bulk_recovery,
        )
        .await
    }

    async fn start(
        db_path: PathBuf,
        device_id: DeviceId,
        connection: Connection,
        readers: Readers,
        models: toasty::Db,
        bulk_recovery: BulkRecovery,
    ) -> Result<Self, CatalogError> {
        let author = log::restore_author(&connection, device_id).await?;
        let (events, _) = broadcast::channel(256);
        Ok(Self {
            inner: Arc::new(CatalogInner {
                device_id,
                connection,
                readers,
                models,
                db_path,
                author: Mutex::new(author),
                bulk_recovery,
                events,
            }),
        })
    }

    pub(crate) async fn lock_author(&self) -> MutexGuard<'_, Author> {
        wait_for_bulk_recovery(&self.inner.bulk_recovery).await;
        self.inner.author.lock().await
    }

    /// The database connection, for tests that inspect tables directly
    /// (not while the catalog is in use: a connection serves one task at a
    /// time).
    #[doc(hidden)]
    pub fn connection_for_tests(&self) -> &Connection {
        &self.inner.connection
    }

    /// The query plan, one line per step, of the query that lists the tracks
    /// matching `filter` (the performance test checks it uses the indexes).
    #[doc(hidden)]
    pub async fn track_plan_for_tests(
        &self,
        filter: TrackFilter,
    ) -> Result<Vec<String>, CatalogError> {
        let query = query_sql::tracks_query(TrackQuery::new().filter(filter))?;
        let mut rows = self
            .inner
            .readers
            .query(
                &format!("EXPLAIN QUERY PLAN {}", query.sql),
                params_from_iter(query.params),
            )
            .await?;
        let mut plan = Vec::new();
        while let Some(row) = rows.next().await? {
            plan.push(row.get::<String>(row.column_count() - 1)?);
        }
        Ok(plan)
    }

    /// Each commit of operations to this catalog, from now on.
    pub fn subscribe_commits(&self) -> broadcast::Receiver<CatalogCommit> {
        self.inner.events.subscribe()
    }

    pub fn device_id(&self) -> DeviceId {
        self.inner.device_id
    }

    pub fn db_path(&self) -> &Path {
        &self.inner.db_path
    }

    pub async fn library_info(&self) -> Result<LibraryInfo, CatalogError> {
        let row = schema::LibraryRow::filter_by_id(1)
            .first()
            .exec(&mut self.inner.models.clone())
            .await?
            .ok_or_else(|| CatalogError::NotFound("library_info row".to_owned()))?;
        Ok(LibraryInfo {
            library_id: row.library_id,
            library_name: row.library_name,
            created_at_ms: row.created_at_ms,
        })
    }

    // ---- The log, as the replication protocol needs it -------------------

    /// The last sequence held from each device.
    pub async fn clock(&self) -> Result<Clock, CatalogError> {
        Ok(self.lock_author().await.applied().clone())
    }

    /// Up to `limit` operations not in `known`, in a causal order, and
    /// whether more remain.
    pub async fn missing_from(
        &self,
        known: &Clock,
        limit: usize,
    ) -> Result<(Vec<Operation>, bool), CatalogError> {
        let reader = self.inner.readers.lease().await?;
        // Keep the author's clock and the reader's view of the log aligned.
        let author = self.lock_author().await;
        log::missing_from(&reader, author.applied(), known, limit).await
    }

    /// Every operation, in appending order.
    pub async fn operations(&self) -> Result<Vec<Operation>, CatalogError> {
        let reader = self.inner.readers.lease().await?;
        log::all(&reader).await
    }

    /// How many operations the log holds.
    pub async fn operation_count(&self) -> Result<u64, CatalogError> {
        let mut rows = self
            .inner
            .readers
            .query("SELECT COUNT(*) FROM operations", ())
            .await?;
        Ok(match rows.next().await? {
            Some(row) => row.get::<i64>(0)?.max(0) as u64,
            None => 0,
        })
    }

    /// Apply operations received from a peer, in the given order. Each must
    /// be causally ready when its turn comes; duplicates are skipped. All or
    /// nothing. Returns how many were applied.
    pub async fn append(&self, operations: Vec<Operation>) -> Result<usize, CatalogError> {
        let mut author = self.lock_author().await;
        let mut next = author.clone();
        let tx = self.inner.connection.unchecked_transaction().await?;
        let mut album_years = (!schema::is_bulk(&tx).await?).then(HashSet::new);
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
            projection::apply(&tx, &operation, self.inner.device_id, album_years.as_mut()).await?;
            log::insert(&tx, &operation).await?;
            next.observe(&operation);
            applied.push(operation);
        }
        if let Some(albums) = album_years {
            // Remote decisions can precede already projected duels.
            if applied.iter().any(|op| op.kind.is_duel()) {
                crate::duels::replay_duels(&tx).await?;
            }
            projection::refresh_album_years(&tx, albums).await?;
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

    /// Atomically check every loaded field and apply a patch. Replication appends
    /// take the same author lock, so no peer write can slip between check and commit.
    /// A conflict rejects the entire patch; callers keep their draft and reload.
    pub async fn edit_tracks(
        &self,
        mut edits: Vec<crate::TrackEdit>,
    ) -> Result<crate::EditResult, CatalogError> {
        let mut seen = HashSet::new();
        for edit in &mut edits {
            // The app measures loudness (ADR 0007).
            if edit.field == TrackField::Loudness {
                return Err(CatalogError::InvalidInput(
                    "Loudness cannot be edited".into(),
                ));
            }
            if !seen.insert((edit.track.clone(), edit.field)) {
                return Err(CatalogError::InvalidInput(
                    "Duplicate field in metadata patch".into(),
                ));
            }
            edit.after = normalize_track_value(edit.after.clone());
            if edit.before.field() != edit.field || edit.after.field() != edit.field {
                return Err(CatalogError::InvalidInput(
                    "Metadata field/value mismatch".into(),
                ));
            }
            match &edit.after {
                TrackValue::Title(s) if s.trim().is_empty() => {
                    return Err(CatalogError::InvalidInput("Title is required".into()));
                }
                TrackValue::TrackNumber(Some(0))
                | TrackValue::DiscNumber(Some(0))
                | TrackValue::Year(Some(0)) => {
                    return Err(CatalogError::InvalidInput(
                        "Numbers must be positive".into(),
                    ));
                }
                _ => {}
            }
        }
        let mut author = self.lock_author().await;
        let mut result = crate::EditResult::default();
        let ids: Vec<_> = edits
            .iter()
            .map(|e| e.track.clone())
            .collect::<HashSet<_>>()
            .into_iter()
            .collect();
        let tracks = self
            .tracks(TrackQuery::new().filter(TrackFilter::Ids(ids)))
            .await?;
        let tracks: HashMap<_, _> = tracks.into_iter().map(|t| (t.id.clone(), t)).collect();
        for edit in &edits {
            if tracks
                .get(&edit.track)
                .is_none_or(|t| t.field(edit.field) != edit.before)
            {
                result.conflicts.push((edit.track.clone(), edit.field));
            }
        }
        if !result.conflicts.is_empty() {
            return Ok(result);
        }
        let mut kinds = Vec::new();
        for edit in edits {
            if edit.before == edit.after {
                continue;
            }
            let track = track_op_id(&edit.track)?;
            kinds.push(OperationKind::SetTrackField {
                track,
                value: edit.after,
            });
        }
        result.written = kinds.len();
        if !kinds.is_empty() {
            self.write_with_artist_rename(&mut author, Timestamp(now_ms()), kinds, None)
                .await?;
        }
        Ok(result)
    }

    /// Renames the artist `from` to `to`: in the artist list of every track
    /// that names it (the entry keeps its sort name; a track that already
    /// names `to` just loses `from`) and as the album artist of every track
    /// that has it, one `SetTrackField` per changed field and track (ADR
    /// 0017). Photos of `from` move to `to` unless it has some. Returns the
    /// number of tracks changed.
    pub async fn rename_artist(&self, from: &str, to: &str) -> Result<usize, CatalogError> {
        if to.trim().is_empty() {
            return Err(CatalogError::InvalidInput("An artist needs a name".into()));
        }
        if from == to {
            return Ok(0);
        }
        let source = ArtistId(grouping::artist_id(from));
        let mut author = self.lock_author().await;
        let mut rows = self
            .inner
            .readers
            .query(
                &format!(
                    "SELECT id, album_artist, {} FROM tracks WHERE {} OR album_artist_id = ?1",
                    crate::util::track_artist_columns("tracks"),
                    grouping::names_artist_eq("tracks", "?1"),
                ),
                [source.0.as_str()],
            )
            .await?;
        let mut kinds = Vec::new();
        let mut tracks = 0;
        while let Some(row) = rows.next().await? {
            let track = track_op_id(&TrackId(row.get(0)?))?;
            let mut artists = read_track_artists(&row, 2)?;
            let mut changed = false;
            if artists.rename(from, to) {
                kinds.push(OperationKind::SetTrackField {
                    track,
                    value: TrackValue::Artists(artists),
                });
                changed = true;
            }
            if row.get::<Option<String>>(1)?.as_deref() == Some(from) {
                kinds.push(OperationKind::SetTrackField {
                    track,
                    value: TrackValue::AlbumArtist(Some(to.to_owned())),
                });
                changed = true;
            }
            tracks += usize::from(changed);
        }
        drop(rows);
        if !kinds.is_empty() {
            let destination = ArtistId(grouping::artist_id(to));
            self.write_with_artist_rename(
                &mut author,
                Timestamp(now_ms()),
                kinds,
                Some((source, destination)),
            )
            .await?;
        }
        Ok(tracks)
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
        let mut author = self.lock_author().await;
        self.write_locked(&mut author, wall, kinds).await
    }

    /// [`Catalog::write_at`] with the author already locked, which keeps
    /// out every other write and every received operation: what the caller
    /// read under the lock is still true.
    pub(crate) async fn write_locked(
        &self,
        author: &mut Author,
        wall: Timestamp,
        kinds: Vec<OperationKind>,
    ) -> Result<Vec<Operation>, CatalogError> {
        self.write_with_artist_rename(author, wall, kinds, None)
            .await
    }

    async fn write_with_artist_rename(
        &self,
        author: &mut Author,
        wall: Timestamp,
        kinds: Vec<OperationKind>,
        rename: Option<(ArtistId, ArtistId)>,
    ) -> Result<Vec<Operation>, CatalogError> {
        let mut next = author.clone();
        let tx = self.inner.connection.unchecked_transaction().await?;
        let mut album_years = (!schema::is_bulk(&tx).await?).then(HashSet::new);
        let mut written = Vec::new();
        for kind in kinds {
            self.write_one(&tx, &mut next, wall, kind, &mut written, &mut album_years)
                .await?;
        }
        if let Some((source, destination)) = rename {
            for kind in renamed_artist_image(&tx, source, destination).await? {
                self.write_one(&tx, &mut next, wall, kind, &mut written, &mut album_years)
                    .await?;
            }
        }
        self.commit(tx, album_years, author, next, &written).await?;
        Ok(written)
    }

    /// Ends a write: the albums' years refreshed, `tx` committed, `next` the
    /// author, `written` announced.
    async fn commit(
        &self,
        tx: turso::transaction::Transaction<'_>,
        album_years: Option<HashSet<String>>,
        author: &mut Author,
        next: Author,
        written: &[Operation],
    ) -> Result<(), CatalogError> {
        if let Some(albums) = album_years {
            projection::refresh_album_years(&tx, albums).await?;
        }
        tx.commit().await?;
        *author = next;
        self.publish(written.to_vec());
        Ok(())
    }

    /// One operation of `next` (after the `Observed` it may need), checked,
    /// applied and logged in `tx`, appended to `written`.
    async fn write_one(
        &self,
        tx: &turso::transaction::Transaction<'_>,
        next: &mut Author,
        wall: Timestamp,
        kind: OperationKind,
        written: &mut Vec<Operation>,
        album_years: &mut Option<HashSet<String>>,
    ) -> Result<(), CatalogError> {
        for operation in next.write(wall, kind).map_err(CatalogError::Write)? {
            operation
                .validate()
                .map_err(|error| CatalogError::InvalidOperation(operation.id, error))?;
            check_live_targets(tx, &operation).await?;
            projection::apply(tx, &operation, self.inner.device_id, album_years.as_mut()).await?;
            // Only a local write outside bulk fill can extend fully current ratings.
            if album_years.is_some()
                && let OperationKind::RecordDuel {
                    left,
                    right,
                    outcome,
                } = operation.kind
            {
                crate::duels::apply_local_duel(tx, left.into(), right.into(), outcome).await?;
            }
            log::insert(tx, &operation).await?;
            written.push(operation);
        }
        Ok(())
    }

    fn publish(&self, operations: Vec<Operation>) {
        if operations.is_empty() {
            return;
        }
        // Nobody listening is fine.
        let _ = self.inner.events.send(CatalogCommit {
            operations: operations.into(),
        });
    }

    /// Ids of the user operations among `written` (skipping `Observed`).
    fn created_ids(written: &[Operation]) -> impl Iterator<Item = ops::OpId> + '_ {
        written
            .iter()
            .filter(|operation| !matches!(operation.kind, OperationKind::Observed { .. }))
            .map(|operation| operation.id)
    }

    /// Registers these tracks, in one write. Their ids, in order. Imports
    /// register theirs with [`Catalog::record_arrivals`], with their files.
    pub async fn register_tracks(
        &self,
        tracks: Vec<NewTrack>,
    ) -> Result<Vec<TrackId>, CatalogError> {
        self.record_arrivals(tracks, Vec::new()).await
    }

    /// Files arrived on this device (imported or downloaded), in one write:
    /// `tracks` (imported) registered; the tracks of `present` (audio files
    /// the device storage has, of these tracks or of others) marked as on
    /// this device; and those of `present` this device has not reported
    /// having, reported (`AcquiredFiles`). An imported track is never there
    /// without its file. The new tracks' ids, in order.
    pub async fn record_arrivals(
        &self,
        tracks: Vec<NewTrack>,
        mut present: Vec<BlobId>,
    ) -> Result<Vec<TrackId>, CatalogError> {
        if tracks.is_empty() && present.is_empty() {
            return Ok(Vec::new());
        }
        present.sort_unstable();
        present.dedup();
        let wall = Timestamp(now_ms());
        let mut author = self.lock_author().await;
        let mut next = author.clone();
        let tx = self.inner.connection.unchecked_transaction().await?;
        let mut album_years = (!schema::is_bulk(&tx).await?).then(HashSet::new);
        let mut written = Vec::new();
        let mut ids = Vec::with_capacity(tracks.len());
        for track in tracks {
            let kind = OperationKind::RegisterTrack(track);
            self.write_one(&tx, &mut next, wall, kind, &mut written, &mut album_years)
                .await?;
            // The track's id is its registration's.
            ids.push(TrackId::from(ops::TrackId(
                written.last().expect("just written").id,
            )));
        }
        let unreported = files::unreported_among(&tx, self.inner.device_id, &present).await?;
        for kind in file_lists(unreported.into_iter().collect(), |blobs| {
            OperationKind::AcquiredFiles { blobs }
        }) {
            self.write_one(&tx, &mut next, wall, kind, &mut written, &mut album_years)
                .await?;
        }
        files::set_on_device(&tx, &present, true).await?;
        self.commit(tx, album_years, &mut author, next, &written)
            .await?;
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
                value: TrackValue::Cover(Some(Cover { blob, size })),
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
        let value = normalize_track_value(value);
        self.write(vec![OperationKind::SetTrackField { track, value }])
            .await
            .map(drop)
    }

    pub async fn delete_track(&self, track: &TrackId) -> Result<(), CatalogError> {
        self.delete_tracks(std::slice::from_ref(track)).await
    }

    /// Delete these tracks, in one write: one operation per chunk of up to
    /// [`ops::MAX_TRACKS_PER_OPERATION`].
    pub async fn delete_tracks(&self, tracks: &[TrackId]) -> Result<(), CatalogError> {
        let mut ids = tracks
            .iter()
            .map(track_op_id)
            .collect::<Result<Vec<_>, CatalogError>>()?;
        ids.sort_unstable();
        ids.dedup();
        if ids.is_empty() {
            return Ok(());
        }
        let kinds = ids
            .chunks(ops::MAX_TRACKS_PER_OPERATION)
            .map(|chunk| OperationKind::DeleteTrack {
                tracks: chunk.to_vec(),
            })
            .collect();
        self.write(kinds).await.map(drop)
    }

    /// This device no longer has the audio files `blobs`, in one write: their
    /// tracks are no longer on this device, and the files it had reported
    /// having are reported gone (`ReleasedFiles`).
    pub async fn released_files(&self, mut blobs: Vec<BlobId>) -> Result<(), CatalogError> {
        if blobs.is_empty() {
            return Ok(());
        }
        blobs.sort_unstable();
        blobs.dedup();
        let wall = Timestamp(now_ms());
        let mut author = self.lock_author().await;
        let mut next = author.clone();
        let tx = self.inner.connection.unchecked_transaction().await?;
        let mut album_years = (!schema::is_bulk(&tx).await?).then(HashSet::new);
        let mut written = Vec::new();
        let reported = files::reported_among(&tx, self.inner.device_id, &blobs).await?;
        for kind in file_lists(reported.into_iter().collect(), |blobs| {
            OperationKind::ReleasedFiles { blobs }
        }) {
            self.write_one(&tx, &mut next, wall, kind, &mut written, &mut album_years)
                .await?;
        }
        files::set_on_device(&tx, &blobs, false).await?;
        self.commit(tx, album_years, &mut author, next, &written)
            .await
    }

    /// The tracks of `blobs` are on this device (`true`) or not: what the
    /// device storage says, which no operation tells. Returns whether a
    /// track changed.
    pub async fn set_on_device(
        &self,
        blobs: &[BlobId],
        on_device: bool,
    ) -> Result<bool, CatalogError> {
        if blobs.is_empty() {
            return Ok(false);
        }
        // Writes share the connection: one at a time.
        let _author = self.lock_author().await;
        let tx = self.inner.connection.unchecked_transaction().await?;
        let changed = files::set_on_device(&tx, blobs, on_device).await?;
        tx.commit().await?;
        Ok(changed > 0)
    }

    /// The tracks on this device are those of `stored`, the audio files the
    /// device storage has (when the library opens, or after missing some of
    /// its changes). Only the tracks that differ are written. Returns whether
    /// a track changed.
    pub async fn reconcile_on_device(&self, stored: &[BlobId]) -> Result<bool, CatalogError> {
        let stored: HashSet<BlobId> = stored.iter().copied().collect();
        let _author = self.lock_author().await;
        let tx = self.inner.connection.unchecked_transaction().await?;
        let marked = files::on_device(&tx).await?;
        let gone: Vec<BlobId> = marked.difference(&stored).copied().collect();
        let arrived: Vec<BlobId> = stored.difference(&marked).copied().collect();
        let changed = files::set_on_device(&tx, &gone, false).await?
            + files::set_on_device(&tx, &arrived, true).await?;
        tx.commit().await?;
        Ok(changed > 0)
    }

    /// Audio files on this device that it has not reported having.
    pub async fn unreported_blobs(&self) -> Result<Vec<BlobId>, CatalogError> {
        let mut rows = self
            .inner
            .readers
            .query(
                "SELECT DISTINCT blob_id FROM tracks
                 WHERE on_device = 1 AND NOT EXISTS (
                     SELECT 1 FROM remote_storage
                     WHERE remote_storage.blob_id = tracks.blob_id AND remote_storage.device = ?1)
                 ORDER BY blob_id",
                [log::device_to_sql(self.inner.device_id)],
            )
            .await?;
        let mut blobs = Vec::new();
        while let Some(row) = rows.next().await? {
            let blob: String = row.get(0)?;
            blobs.push(BlobId::parse_text(&blob).map_err(invalid_id)?);
        }
        Ok(blobs)
    }

    /// The members that reported having `blob`.
    pub async fn file_holders(&self, blob: &BlobId) -> Result<Vec<Device>, CatalogError> {
        let mut holders = self.file_holders_among(std::slice::from_ref(blob)).await?;
        Ok(holders.remove(blob).unwrap_or_default())
    }

    /// Reuse only overlaps with the previous window of the same revision.
    /// The report includes negative lookups so scrolling past missing files
    /// does not keep querying them.
    pub async fn reported_availability(
        &self,
        device: DeviceId,
        blobs: &[BlobId],
        albums: &[AlbumId],
        artists: &[ArtistId],
        previous: Option<&ReportedAvailability>,
    ) -> Result<ReportedAvailability, CatalogError> {
        let previous = previous.filter(|v| v.device == device);
        let mut result = ReportedAvailability {
            device,
            blobs: HashSet::new(),
            missing: HashSet::new(),
            albums: HashMap::new(),
            artists: HashMap::new(),
        };
        let mut needed = Vec::new();
        for blob in blobs {
            if previous.is_some_and(|p| p.blobs.contains(blob)) {
                result.blobs.insert(*blob);
            } else if previous.is_some_and(|p| p.missing.contains(blob)) {
                result.missing.insert(*blob);
            } else {
                needed.push(*blob)
            }
        }
        if !needed.is_empty() {
            needed.sort_unstable_by_key(|blob| blob.0);
            needed.dedup();
            let reader = self.inner.readers.lease().await?;
            let found = files::reported_among(&reader, device, &needed).await?;
            result
                .missing
                .extend(needed.into_iter().filter(|b| !found.contains(b)));
            result.blobs.extend(found);
        }
        let mut groups = Vec::new();
        for album in albums {
            if result.albums.contains_key(album) {
                continue;
            }
            if let Some(count) = previous.and_then(|r| r.albums.get(album)) {
                result.albums.insert(album.clone(), *count);
            } else {
                groups.push(album.0.clone());
                result.albums.insert(album.clone(), 0);
            }
        }
        for (id, count) in self.reported_counts(device, &groups, false).await? {
            result.albums.insert(AlbumId(id), count);
        }
        groups.clear();
        for artist in artists {
            if result.artists.contains_key(artist) {
                continue;
            }
            if let Some(count) = previous.and_then(|r| r.artists.get(artist)) {
                result.artists.insert(artist.clone(), *count);
            } else {
                groups.push(artist.0.clone());
                result.artists.insert(artist.clone(), 0);
            }
        }
        for (id, count) in self.reported_counts(device, &groups, true).await? {
            result.artists.insert(ArtistId(id), count);
        }
        Ok(result)
    }

    /// One count per tag for the tag grid. A track can have several
    /// concurrent associations with the same tag, so use the distinct view.
    pub async fn reported_tags(
        &self,
        device: DeviceId,
    ) -> Result<HashMap<TagId, u32>, CatalogError> {
        let mut rows = self.inner.readers.query(
            "SELECT tt.tag_id, COUNT(*) FROM track_tags tt
             JOIN tracks t ON t.id = tt.track_id
             WHERE EXISTS (SELECT 1 FROM remote_storage r WHERE r.blob_id = t.blob_id AND r.device = ?1)
             GROUP BY tt.tag_id", params![log::device_to_sql(device)]).await?;
        let mut tags = HashMap::new();
        while let Some(row) = rows.next().await? {
            tags.insert(
                TagId(row.get(0)?),
                i64_to_u32(row.get(1)?, "reported_tracks")?,
            );
        }
        Ok(tags)
    }

    async fn reported_counts(
        &self,
        device: DeviceId,
        ids: &[String],
        artists: bool,
    ) -> Result<Vec<(String, u32)>, CatalogError> {
        let mut counts = Vec::new();
        for chunk in ids.chunks(400) {
            let keys = (2..chunk.len() + 2)
                .map(|i| format!("?{i}"))
                .collect::<Vec<_>>()
                .join(",");
            let source = if artists {
                grouping::artist_tracks("credits", Some(&keys))
            } else {
                format!(
                    "(SELECT album_id AS artist_key, blob_id FROM tracks WHERE album_id IN ({keys})) AS credits"
                )
            };
            let sql=format!("SELECT artist_key, COUNT(*) FROM {source}
                WHERE EXISTS (SELECT 1 FROM remote_storage r WHERE r.blob_id = credits.blob_id AND r.device = ?1)
                GROUP BY artist_key");
            let mut values = vec![turso::Value::Integer(log::device_to_sql(device))];
            values.extend(chunk.iter().cloned().map(turso::Value::Text));
            let mut rows = self
                .inner
                .readers
                .query(&sql, params_from_iter(values))
                .await?;
            while let Some(row) = rows.next().await? {
                counts.push((row.get(0)?, i64_to_u32(row.get(1)?, "reported_tracks")?));
            }
        }
        Ok(counts)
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
                "SELECT devices.id, devices.key, devices.name, devices.platform, remote_storage.blob_id \
                 FROM remote_storage JOIN devices ON devices.id = remote_storage.device \
                 WHERE remote_storage.blob_id IN ({placeholders}) AND devices.removed = 0 \
                 ORDER BY devices.name COLLATE NOCASE, devices.id"
            );
            let ids: Vec<String> = chunk.iter().map(|blob| blob.to_text()).collect();
            let mut rows = self
                .inner
                .readers
                .query(&sql, params_from_iter(ids))
                .await?;
            while let Some(row) = rows.next().await? {
                let blob: String = row.get(4)?;
                let blob = BlobId::parse_text(&blob).map_err(invalid_id)?;
                holders
                    .entry(blob)
                    .or_default()
                    .push(device_from_row(&row)?);
            }
        }
        Ok(holders)
    }

    pub async fn record_play(&self, track: &TrackId, seconds: u32) -> Result<(), CatalogError> {
        let track = track_op_id(track)?;
        self.write(vec![OperationKind::RecordPlay { track, seconds }])
            .await
            .map(drop)
    }

    pub async fn record_play_intent(&self, source: PlaySource) -> Result<(), CatalogError> {
        self.write(vec![OperationKind::RecordPlayIntent { source }])
            .await
            .map(drop)
    }

    /// Every tag has an image from its creation: `image` is a picture
    /// already placed in the library.
    pub async fn create_tag(
        &self,
        name: impl Into<String>,
        image: ops::Cover,
    ) -> Result<TagId, CatalogError> {
        let written = self
            .write(vec![OperationKind::RegisterTag {
                name: name.into(),
                image,
            }])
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
        self.write(vec![OperationKind::SetTagField {
            tag,
            value: TagValue::Name(name.into()),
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
        // Read and compared parsed: two spellings of one id are one track or
        // one tag.
        let tag = tag_op_id(tag)?;
        let key = projection::tag_key(tag);
        let mut author = self.lock_author().await;
        let mut rows = self
            .inner
            .connection
            .query(
                "SELECT track_id FROM track_tag_associations WHERE tag_id = ?1",
                [key.as_str()],
            )
            .await?;
        let mut seen = HashSet::new();
        while let Some(row) = rows.next().await? {
            seen.insert(track_op_id(&TrackId(row.get(0)?))?);
        }
        drop(rows);
        let mut tracks = tracks
            .iter()
            .map(track_op_id)
            .collect::<Result<Vec<_>, CatalogError>>()?;
        tracks.retain(|track| seen.insert(*track));
        if tracks.is_empty() {
            return Ok(());
        }
        // After the last track carrying the tag: an untagged track keeps its
        // position row, which must not count.
        let mut rows = self
            .inner
            .connection
            .query(
                "SELECT position FROM track_tag_positions
                 WHERE tag_id = ?1
                   AND track_id IN (SELECT track_id FROM track_tag_associations WHERE tag_id = ?1)
                 ORDER BY position DESC LIMIT 1",
                [key.as_str()],
            )
            .await?;
        let max = rows
            .next()
            .await?
            .map(|r| r.get::<Vec<u8>>(0))
            .transpose()?
            .map(ops::Position::from_bytes)
            .transpose()
            .map_err(position_error)?;
        drop(rows);
        let positions =
            ops::Position::spread(max.as_ref(), None, tracks.len()).map_err(position_error)?;
        let mut entries: Vec<_> = tracks.into_iter().zip(positions).collect();
        entries.sort_by_key(|(track, _)| *track);
        let kinds = entries
            .chunks(ops::MAX_TAG_ADDS_PER_OPERATION)
            .map(|chunk| OperationKind::AddTagToTrack {
                tag,
                entries: chunk.to_vec(),
            })
            .collect();
        self.write_locked(&mut author, Timestamp(now_ms()), kinds)
            .await
            .map(drop)
    }

    /// Move tracks just before or just after a track of the tag, keeping
    /// their order relative to each other.
    pub async fn move_tracks_in_tag(
        &self,
        tag: &TagId,
        tracks: &[TrackId],
        placement: &Placement,
    ) -> Result<(), CatalogError> {
        let mut author = self.lock_author().await;
        let mut rows = self.inner.connection.query(
            "SELECT p.track_id, p.position FROM track_tag_positions p
             WHERE p.tag_id = ?1 AND p.track_id IN (SELECT track_id FROM track_tag_associations WHERE tag_id = ?1)
             ORDER BY p.position, p.track_id", [tag.0.as_str()]).await?;
        let mut ordered = Vec::new();
        while let Some(row) = rows.next().await? {
            ordered.push((
                TrackId(row.get(0)?),
                ops::Position::from_bytes(row.get(1)?).map_err(position_error)?,
            ));
        }
        drop(rows);
        let old: HashMap<_, _> = ordered.iter().cloned().collect();
        let mut moved = HashSet::new();
        for track in tracks {
            if !moved.insert(track.clone()) || !old.contains_key(track) {
                return Err(CatalogError::InvalidInput(
                    "Moved tracks must be distinct members of the tag".into(),
                ));
            }
        }
        let (Placement::Before(anchor) | Placement::After(anchor)) = placement;
        if moved.contains(anchor) || !old.contains_key(anchor) {
            return Err(CatalogError::InvalidInput(
                "Destination must be an unmoved member of the tag".into(),
            ));
        }
        if tracks.is_empty() {
            return Ok(());
        }
        // The moved tracks keep their order relative to each other, whatever
        // order they were given in (a selection is not in list order).
        let (moving, rest): (Vec<_>, Vec<_>) =
            ordered.into_iter().partition(|(id, _)| moved.contains(id));
        let ordered = rest;
        let anchor = ordered.iter().position(|(id, _)| id == anchor).unwrap();
        let index = match placement {
            Placement::Before(_) => anchor,
            Placement::After(_) => anchor + 1,
        };
        let mut start = index;
        let mut end = index;
        if index > 0 && index < ordered.len() && ordered[index - 1].1 == ordered[index].1 {
            let tied = &ordered[index].1;
            while start > 0 && ordered[start - 1].1 == *tied {
                start -= 1;
            }
            while end < ordered.len() && ordered[end].1 == *tied {
                end += 1;
            }
        }
        let mut sequence: Vec<_> = ordered[start..index]
            .iter()
            .map(|(id, _)| id.clone())
            .collect();
        sequence.extend(moving.into_iter().map(|(id, _)| id));
        sequence.extend(ordered[index..end].iter().map(|(id, _)| id.clone()));
        let lower = start.checked_sub(1).map(|i| &ordered[i].1);
        let upper = ordered.get(end).map(|(_, p)| p);
        let positions =
            ops::Position::spread(lower, upper, sequence.len()).map_err(position_error)?;
        let tag = tag_op_id(tag)?;
        let mut kinds = Vec::new();
        for (track, position) in sequence.into_iter().zip(positions) {
            if old.get(&track) != Some(&position) {
                kinds.push(OperationKind::MoveTrackInTag {
                    track: track_op_id(&track)?,
                    tag,
                    position,
                });
            }
        }
        self.write_locked(&mut author, Timestamp(now_ms()), kinds)
            .await
            .map(drop)
    }

    /// Take the tag off these tracks, in one write: one operation per chunk of
    /// up to [`ops::MAX_TRACKS_PER_OPERATION`].
    pub async fn remove_tag_from_tracks(
        &self,
        tag: &TagId,
        tracks: &[TrackId],
    ) -> Result<(), CatalogError> {
        let mut ids = tracks
            .iter()
            .map(track_op_id)
            .collect::<Result<Vec<_>, CatalogError>>()?;
        ids.sort_unstable();
        ids.dedup();
        if ids.is_empty() {
            return Ok(());
        }
        let tag = tag_op_id(tag)?;
        let kinds = ids
            .chunks(ops::MAX_TRACKS_PER_OPERATION)
            .map(|chunk| OperationKind::RemoveTagFromTrack {
                tag,
                tracks: chunk.to_vec(),
            })
            .collect();
        self.write(kinds).await.map(drop)
    }

    /// During the first sync, keep the log and primary projection current
    /// on each page. Ratings, browsing views and search become available once
    /// the fill has finished. The joining app activates the library then.
    pub async fn fill_bulk<T>(&self, fill: impl Future<Output = T>) -> Result<T, CatalogError> {
        let mut guard = {
            let _author = self.lock_author().await;
            let tx = self.inner.connection.unchecked_transaction().await?;
            if !schema::is_bulk(&tx).await? {
                schema::begin_bulk(&tx).await?;
            }
            tx.commit().await?;
            let guard = BulkFillGuard {
                catalog: self.clone(),
                runtime: tokio::runtime::Handle::current(),
                armed: true,
            };
            // A crash during the fill may lose its last pages, which the
            // next sync pulls again; WAL keeps the file consistent.
            set_synchronous(&self.inner.connection, "NORMAL").await?;
            guard
        };
        let filled = fill.await;
        let finish = self.spawn_bulk_finish(&guard.runtime);
        guard.armed = false;
        finish.await.map_err(|error| {
            CatalogError::Corrupt(format!("bulk fill finalization failed: {error}"))
        })??;
        Ok(filled)
    }

    async fn finish_bulk_locked(&self) -> Result<(), CatalogError> {
        // The final commit syncs every page committed before it.
        set_synchronous(&self.inner.connection, "FULL").await?;
        let tx = self.inner.connection.unchecked_transaction().await?;
        if schema::is_bulk(&tx).await? {
            projection::finish_bulk(&tx).await?;
        }
        tx.commit().await?;
        Ok(())
    }

    fn spawn_bulk_finish(
        &self,
        runtime: &tokio::runtime::Handle,
    ) -> tokio::task::JoinHandle<Result<(), CatalogError>> {
        let (tx, rx) = watch::channel(false);
        {
            let mut recovery = self
                .inner
                .bulk_recovery
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            *recovery = Some(rx);
        }
        let catalog = self.clone();
        runtime.spawn(async move {
            let result = {
                let _author = catalog.inner.author.lock().await;
                catalog.finish_bulk_locked().await
            };
            {
                let mut recovery = catalog
                    .inner
                    .bulk_recovery
                    .lock()
                    .unwrap_or_else(|e| e.into_inner());
                if recovery
                    .as_ref()
                    .is_some_and(|current| current.same_channel(&tx.subscribe()))
                {
                    *recovery = None;
                }
            }
            let _ = tx.send(true);
            result
        })
    }

    /// Empty the projected tables and replay the whole log into them (ADR
    /// 0001, section 1). Tests check equivalence with incremental apply.
    pub async fn rebuild(&self) -> Result<(), CatalogError> {
        let _author = self.lock_author().await;
        let tx = self.inner.connection.unchecked_transaction().await?;
        // Not the log's: kept (see `schema`).
        let on_device: Vec<BlobId> = files::on_device(&tx).await?.into_iter().collect();
        schema::begin_bulk(&tx).await?;
        for table in schema::PROJECTION_TABLES {
            tx.execute(&format!("DELETE FROM {table}"), ()).await?;
        }
        for operation in log::all(&tx).await? {
            projection::apply(&tx, &operation, self.inner.device_id, None).await?;
        }
        // The replay gave new tracks a first value: replaced by the kept one.
        tx.execute("UPDATE tracks SET on_device = 0 WHERE on_device <> 0", ())
            .await?;
        files::set_on_device(&tx, &on_device, true).await?;
        projection::finish_bulk(&tx).await?;
        tx.commit().await?;
        Ok(())
    }

    // ---- Files being downloaded (not in the log) ---------------------------

    /// The files this device is downloading are these, as the device storage
    /// says when the library opens (ADR 0005).
    pub async fn set_downloading(&self, blobs: &[BlobId]) -> Result<(), CatalogError> {
        // Writes share the connection: one at a time.
        let _author = self.lock_author().await;
        let tx = self.inner.connection.unchecked_transaction().await?;
        tx.execute("DELETE FROM downloading", ()).await?;
        for chunk in blobs.chunks(400) {
            let values = vec!["(?)"; chunk.len()].join(", ");
            // A Vec, not a mapped iterator: a closure held across the await
            // would keep callers' futures from being provably `Send`.
            let ids: Vec<String> = chunk.iter().map(|blob| blob.to_text()).collect();
            tx.execute(
                &format!("INSERT OR IGNORE INTO downloading (blob_id) VALUES {values}"),
                params_from_iter(ids),
            )
            .await?;
        }
        tx.commit().await?;
        Ok(())
    }

    /// Downloads changed, in one write (ADR 0005).
    pub async fn record_download_changes(
        &self,
        changes: &crate::DownloadChanges,
    ) -> Result<(), CatalogError> {
        if changes.is_empty() {
            return Ok(());
        }
        let _author = self.lock_author().await;
        let tx = self.inner.connection.unchecked_transaction().await?;
        let rows = |table: &'static str| {
            move |list: &[String]| {
                format!(
                    "INSERT OR IGNORE INTO {table} (blob_id) VALUES {}",
                    files::value_rows(list)
                )
            }
        };
        let delete = |table: &'static str| {
            move |list: &[String]| {
                format!(
                    "DELETE FROM {table} WHERE blob_id IN ({})",
                    files::in_list(list)
                )
            }
        };
        files::execute_by_blob_lists(&tx, &[], &changes.unqueued, delete("pending_downloads"))
            .await?;
        files::execute_by_blob_lists(&tx, &[], &changes.queued, rows("pending_downloads")).await?;
        files::execute_by_blob_lists(&tx, &[], &changes.ended, delete("downloading")).await?;
        files::execute_by_blob_lists(&tx, &[], &changes.began, rows("downloading")).await?;
        files::set_on_device(&tx, &changes.arrived, true).await?;
        tx.commit().await?;
        Ok(())
    }

    /// The files queued for download are these, when the library opens or reconciles.
    pub async fn set_pending_downloads(&self, blobs: &[BlobId]) -> Result<(), CatalogError> {
        let _author = self.lock_author().await;
        let tx = self.inner.connection.unchecked_transaction().await?;
        tx.execute("DELETE FROM pending_downloads", ()).await?;
        for chunk in blobs.chunks(400) {
            let values = vec!["(?)"; chunk.len()].join(", ");
            let ids: Vec<String> = chunk.iter().map(|blob| blob.to_text()).collect();
            tx.execute(
                &format!("INSERT OR IGNORE INTO pending_downloads (blob_id) VALUES {values}"),
                params_from_iter(ids),
            )
            .await?;
        }
        tx.commit().await?;
        Ok(())
    }

    // ---- Reading ----------------------------------------------------------

    pub async fn tracks(&self, query: TrackQuery) -> Result<Vec<Track>, CatalogError> {
        let query = query_sql::tracks_query(query)?;
        let connection = self.inner.readers.lease().await?;
        let mut rows = connection
            .query(&query.sql, params_from_iter(query.params))
            .await?;
        let mut tracks = Vec::new();
        while let Some(row) = rows.next().await? {
            let blob: String = row.get(1)?;
            tracks.push(Track {
                id: TrackId(row.get(0)?),
                blob_id: BlobId::parse_text(&blob).map_err(invalid_id)?,
                size_bytes: row.get::<i64>(2)? as u64,
                duration_seconds: i64_to_u32(row.get(3)?, "duration")?,
                title: row.get(4)?,
                album_id: AlbumId(row.get(5)?),
                album: row.get(6)?,
                album_artist: row.get(7)?,
                album_artist_sort_name: row.get(14)?,
                lyrics: row.get(15)?,
                timed_lyrics: row
                    .get::<Option<Vec<u8>>>(16)?
                    .as_deref()
                    .map(ops::wire::decode_timed_lyrics)
                    .transpose()
                    .map_err(|error| CatalogError::Corrupt(format!("timed lyrics: {error}")))?,
                track_number: row.get::<Option<i64>>(8)?.map(|value| value as u32),
                disc_number: row.get::<Option<i64>>(9)?.map(|value| value as u32),
                year: row.get::<Option<i64>>(10)?.map(|value| value as u32),
                cover_art: option_blob(row.get(11)?)?,
                cover_art_size_bytes: row.get::<Option<i64>>(12)?.map(|value| value as u64),
                listen_count: row.get::<i64>(13)? as u64,
                loudness: row
                    .get::<Option<i64>>(17)?
                    .and_then(|hundredths| i16::try_from(hundredths).ok())
                    .map(Loudness::from_hundredths),
                elo: crate::duels::read_elo(&row, 18)?,
                artists: read_track_artists(&row, 20)?,
            });
        }
        Ok(tracks)
    }

    /// The tags of one track, ordered by tag id.
    pub async fn track_tags(&self, track: &TrackId) -> Result<Vec<TagId>, CatalogError> {
        let mut rows = self
            .inner
            .readers
            .query(
                "SELECT tag_id FROM track_tags WHERE track_id = ?1 ORDER BY tag_id",
                [track.0.as_str()],
            )
            .await?;
        let mut tags = Vec::new();
        while let Some(row) = rows.next().await? {
            tags.push(TagId(row.get(0)?));
        }
        Ok(tags)
    }

    /// Sets the loudness of these tracks, `None`: measured, and there is
    /// none (ADR 0007), in one write. Only of the tracks that still exist and
    /// are still not measured, checked under the author lock: a track deleted
    /// meanwhile fails nothing, and a value another device measured is kept.
    pub async fn set_loudness(
        &self,
        measured: Vec<(TrackId, Option<Loudness>)>,
    ) -> Result<(), CatalogError> {
        if measured.is_empty() {
            return Ok(());
        }
        let mut author = self.lock_author().await;
        let ids: Vec<String> = measured.iter().map(|(track, _)| track.0.clone()).collect();
        let mut unmeasured = HashSet::new();
        for chunk in ids.chunks(400) {
            let placeholders = vec!["?"; chunk.len()].join(", ");
            let mut rows = self
                .inner
                .connection
                .query(
                    &format!(
                        "SELECT id FROM tracks WHERE loudness_v = X'' AND id IN ({placeholders})"
                    ),
                    params_from_iter(chunk.to_vec()),
                )
                .await?;
            while let Some(row) = rows.next().await? {
                unmeasured.insert(row.get::<String>(0)?);
            }
        }
        let mut kinds = Vec::with_capacity(unmeasured.len());
        for (track, loudness) in measured {
            // Removed: a track given twice is measured once.
            if !unmeasured.remove(&track.0) {
                continue;
            }
            let track = track_op_id(&track)?;
            kinds.push(OperationKind::SetTrackField {
                track,
                value: TrackValue::Loudness(loudness),
            });
        }
        if kinds.is_empty() {
            return Ok(());
        }
        self.write_locked(&mut author, Timestamp(now_ms()), kinds)
            .await
            .map(drop)
    }

    /// Up to `limit` tracks whose audio file is on this device and whose
    /// loudness was never measured, in id order after `after`: a caller going
    /// through them all passes the last one it was given.
    pub async fn tracks_to_measure(
        &self,
        after: Option<&TrackId>,
        limit: usize,
    ) -> Result<Vec<(TrackId, BlobId)>, CatalogError> {
        let mut rows = self
            .inner
            .readers
            .query(
                "SELECT id, blob_id FROM tracks
                 WHERE id > ?1 AND on_device = 1 AND loudness_v = X''
                 ORDER BY id
                 LIMIT ?2",
                params![
                    after.map(|track| track.0.as_str()).unwrap_or_default(),
                    limit as i64
                ],
            )
            .await?;
        let mut tracks = Vec::new();
        while let Some(row) = rows.next().await? {
            let blob = BlobId::parse_text(&row.get::<String>(1)?).map_err(invalid_id)?;
            tracks.push((TrackId(row.get(0)?), blob));
        }
        Ok(tracks)
    }

    /// How many tracks [`Catalog::tracks_to_measure`] goes through.
    pub async fn count_tracks_to_measure(&self) -> Result<usize, CatalogError> {
        let mut rows = self
            .inner
            .readers
            .query(
                "SELECT COUNT(*) FROM tracks WHERE on_device = 1 AND loudness_v = X''",
                (),
            )
            .await?;
        match rows.next().await? {
            Some(row) => Ok(row.get::<i64>(0)? as usize),
            None => Ok(0),
        }
    }

    /// The loudness this track is played at (ADR 0007): that of its album,
    /// the measured tracks of the whole album counted, or its own if it has
    /// no album (blank album names included: their tracks are grouped by
    /// artist, not an album). `None` if nothing is measured.
    ///
    /// An album's loudness is that of its tracks played one after the other:
    /// the duration-weighted power average, `10·log10(Σ dᵢ·10^(Lᵢ/10) / Σ dᵢ)`.
    /// In hundredths of LUFS, `10^(L/10)` is `10^(h/1000)`.
    pub async fn playback_loudness(
        &self,
        track: &TrackId,
    ) -> Result<Option<Loudness>, CatalogError> {
        // `grouping::is_unknown_album`, in SQL.
        let loose =
            "(instr(tracks.album_id, char(0)) = 0 AND tracks.album_id LIKE 'unknown-album:%')";
        // A loose track is played at its own loudness, whatever its
        // duration; only a named album's tracks are averaged.
        let sql = format!(
            "SELECT CASE WHEN {loose} THEN tracks.loudness ELSE (
                 SELECT CAST(round(1000.0 * log10(
                     sum(album.duration_seconds * pow(10.0, album.loudness / 1000.0))
                     / sum(album.duration_seconds))) AS INTEGER)
                 FROM tracks AS album
                 WHERE album.album_id = tracks.album_id
                     AND album.loudness IS NOT NULL AND album.duration_seconds > 0
             ) END
             FROM tracks
             WHERE tracks.id = ?1"
        );
        let mut rows = self.inner.readers.query(&sql, [track.0.as_str()]).await?;
        let Some(row) = rows.next().await? else {
            return Ok(None);
        };
        // An average of loudnesses written from an `i16` stays in its range.
        Ok(row
            .get::<Option<i64>>(0)?
            .map(|hundredths| Loudness::from_hundredths(hundredths as i16)))
    }

    pub async fn track(&self, id: &TrackId) -> Result<Option<Track>, CatalogError> {
        let query = TrackQuery::new()
            .filter(TrackFilter::id(id.clone()))
            .limit(1);
        Ok(self.tracks(query).await?.into_iter().next())
    }

    /// Stream one consistent ordered query result without collecting its IDs.
    pub async fn track_id_rows(&self, query: TrackQuery) -> Result<TrackIdRows, CatalogError> {
        let query = query_sql::track_ids_query(query)?;
        let rows = self
            .inner
            .readers
            .query(&query.sql, params_from_iter(query.params))
            .await?;
        Ok(TrackIdRows(rows))
    }

    /// Only the ids of the tracks a query matches, in its order.
    pub async fn track_ids(&self, query: TrackQuery) -> Result<Vec<TrackId>, CatalogError> {
        let query = query_sql::track_ids_query(query)?;
        let mut rows = self
            .inner
            .readers
            .query(&query.sql, params_from_iter(query.params))
            .await?;
        let mut ids = Vec::new();
        while let Some(row) = rows.next().await? {
            ids.push(TrackId(row.get(0)?));
        }
        Ok(ids)
    }

    /// Live tracks whose audio is this blob.
    pub async fn tracks_with_blob(&self, blob: &BlobId) -> Result<Vec<TrackId>, CatalogError> {
        let mut rows = self
            .inner
            .readers
            .query(
                "SELECT id FROM tracks WHERE blob_id = ?1 ORDER BY id",
                [blob.to_text()],
            )
            .await?;
        let mut ids = Vec::new();
        while let Some(row) = rows.next().await? {
            ids.push(TrackId(row.get(0)?));
        }
        Ok(ids)
    }

    /// A track without a cover of its own shows its album's.
    pub async fn track_view_rows(
        &self,
        query: TrackQuery,
    ) -> Result<Vec<CatalogTrackRow>, CatalogError> {
        let query = query_sql::track_view_rows_query(query)?;
        let mut rows = self
            .inner
            .readers
            .query_maybe_cached(&query.sql, params_from_iter(query.params), query.cacheable)
            .await?;
        let mut tracks = Vec::new();
        while let Some(row) = rows.next().await? {
            tracks.push(CatalogTrackRow {
                track_id: TrackId(row.get(0)?),
                blob_id: option_blob(row.get(1)?)?,
                blob_size_bytes: row.get::<Option<i64>>(2)?.map(|value| value as u64),
                title: row.get(3)?,
                artist_id: option_id(row.get::<Option<String>>(4)?),
                artist_name: row.get(5)?,
                artists: crate::types::artist_links(&read_track_artists(&row, 17)?),
                album_id: AlbumId(row.get(6)?),
                album_title: row.get(7)?,
                artwork_blob_id: option_blob(row.get(8)?)?,
                artwork_size_bytes: row.get::<Option<i64>>(9)?.map(|value| value as u64),
                duration_seconds: i64_to_u32(row.get(10)?, "duration")?,
                track_number: row.get::<Option<i64>>(11)?.map(|value| value as u32),
                disc_number: row.get::<Option<i64>>(12)?.map(|value| value as u32),
                year: row.get::<Option<i64>>(13)?.map(|value| value as u32),
                listen_count: row.get::<i64>(14)?.max(0) as u64,
                elo: crate::duels::read_elo(&row, 15)?,
            });
        }
        drop(rows);
        let wanted: Vec<String> = tracks
            .iter()
            .filter(|track| track.artwork_blob_id.is_none() || track.artwork_size_bytes.is_none())
            .map(|track| &track.album_id)
            // Loose tracks do not share artwork just because they share a virtual group.
            .filter(|album| crate::grouping::shares_artwork(&album.0))
            .map(|album| album.0.clone())
            .collect();
        let covers = self.album_covers(wanted).await?;
        for track in &mut tracks {
            let Some((blob, size)) = covers.get(&track.album_id.0) else {
                continue;
            };
            if track.artwork_blob_id.is_none() {
                track.artwork_blob_id = Some(*blob);
            }
            if track.artwork_size_bytes.is_none() {
                track.artwork_size_bytes = *size;
            }
        }
        Ok(tracks)
    }

    /// The cover of each of these albums that has one: that of its first
    /// track (disc, then number, then id) that has a cover. Drive the lookup
    /// from the requested albums so the track index provides cover order.
    pub(crate) async fn album_covers(
        &self,
        mut album_ids: Vec<String>,
    ) -> Result<HashMap<String, (BlobId, Option<u64>)>, CatalogError> {
        let mut covers = HashMap::new();
        album_ids.sort_unstable();
        album_ids.dedup();
        for chunk in album_ids.chunks(400) {
            let placeholders = vec!["(?)"; chunk.len()].join(", ");
            let sql = format!(
                "WITH wanted(album) AS (VALUES {placeholders})
                 SELECT tracks.album_id, tracks.cover_blob_id, tracks.cover_size
                 FROM wanted CROSS JOIN tracks ON tracks.id = (
                    SELECT id FROM tracks AS covered
                    WHERE covered.album_id = wanted.album AND covered.cover_blob_id IS NOT NULL
                    ORDER BY covered.disc_number, covered.track_number, covered.id LIMIT 1
                 )"
            );
            let mut rows = self
                .inner
                .readers
                .query(&sql, params_from_iter(chunk.to_vec()))
                .await?;
            while let Some(row) = rows.next().await? {
                let album: String = row.get(0)?;
                let blob: String = row.get(1)?;
                let blob = BlobId::parse_text(&blob).map_err(invalid_id)?;
                let size = row.get::<Option<i64>>(2)?.map(|size| size.max(0) as u64);
                covers.entry(album).or_insert((blob, size));
            }
        }
        Ok(covers)
    }

    /// What a text finds across artists, albums and tracks: at most `limit`
    /// hits in one score-ordered list, keeping those scoring at least half of
    /// the best hit. Served by a single full-text query against
    /// `search_entries_fts`. Blank text, or text with no word, finds nothing.
    pub async fn search(
        &self,
        text: &str,
        limit: usize,
    ) -> Result<Vec<SearchResult>, CatalogError> {
        if limit == 0 {
            return Ok(Vec::new());
        }
        let Some(query) = search::query(text) else {
            return Ok(Vec::new());
        };
        let mut rows = self
            .inner
            .readers
            .query(
                &format!(
                    "SELECT kind, entity_id, fts_score(search_text, ?1) AS score \
                     FROM search_entries \
                     WHERE fts_match(search_text, ?1) \
                     ORDER BY score DESC LIMIT {limit}"
                ),
                [query],
            )
            .await?;

        let mut hits = Vec::new();
        let mut floor = f64::NEG_INFINITY;
        while let Some(row) = rows.next().await? {
            let score: f64 = row.get(2)?;
            if score < floor {
                break;
            }
            if hits.is_empty() {
                floor = score_floor(score);
            }
            let kind: String = row.get(0)?;
            let id: String = row.get(1)?;
            hits.push(search_item_from_row(&kind, id)?);
        }
        drop(rows);
        self.hydrate_search_results(hits).await
    }

    // ---- Search history (device-local, not in the log) ---------------------

    /// The last clicked search items on this device, newest first (at most
    /// `SEARCH_HISTORY_LIMIT`). Entries whose track, album or artist no longer
    /// exists are skipped.
    pub async fn search_history(&self) -> Result<Vec<SearchResult>, CatalogError> {
        let mut rows = self
            .inner
            .readers
            .query(
                "SELECT kind, entity_id FROM search_history ORDER BY used_at_ms DESC LIMIT ?1",
                [SEARCH_HISTORY_LIMIT as i64],
            )
            .await?;
        let mut hits = Vec::new();
        while let Some(row) = rows.next().await? {
            let kind: String = row.get(0)?;
            let id: String = row.get(1)?;
            hits.push(search_item_from_row(&kind, id)?);
        }
        drop(rows);
        self.hydrate_search_results(hits).await
    }

    /// Record a clicked search item, drop entries whose entity no longer
    /// exists, and keep at most `SEARCH_HISTORY_LIMIT` newest rows.
    pub async fn record_search_history(&self, item: &SearchItem) -> Result<(), CatalogError> {
        let _author = self.lock_author().await;
        let tx = self.inner.connection.unchecked_transaction().await?;
        let prev: i64 = {
            let mut rows = tx
                .query(
                    "SELECT COALESCE(MAX(used_at_ms), 0) FROM search_history",
                    (),
                )
                .await?;
            match rows.next().await? {
                Some(row) => row.get(0)?,
                None => 0,
            }
        };
        let used_at_ms = (now_ms() as i64).max(prev.saturating_add(1));
        let (kind, id) = match item {
            SearchItem::Artist(id) => ("artist", id.0.as_str()),
            SearchItem::Album(id) => ("album", id.0.as_str()),
            SearchItem::Track(id) => ("track", id.0.as_str()),
        };
        tx.execute(
            "INSERT INTO search_history (kind, entity_id, used_at_ms) \
             VALUES (?1, ?2, ?3) \
             ON CONFLICT (kind, entity_id) DO UPDATE SET used_at_ms = excluded.used_at_ms",
            params![kind, id, used_at_ms],
        )
        .await?;
        tx.execute(
            "DELETE FROM search_history \
             WHERE (kind = 'track' AND NOT EXISTS (SELECT 1 FROM tracks WHERE id = entity_id)) \
                OR (kind = 'album' AND NOT EXISTS (SELECT 1 FROM albums WHERE id = entity_id)) \
                OR (kind = 'artist' AND NOT EXISTS (SELECT 1 FROM artists WHERE id = entity_id))",
            (),
        )
        .await?;
        tx.execute(
            "DELETE FROM search_history \
             WHERE used_at_ms < ( \
                 SELECT used_at_ms FROM search_history \
                 ORDER BY used_at_ms DESC \
                 LIMIT 1 OFFSET ?1 \
             )",
            [(SEARCH_HISTORY_LIMIT - 1) as i64],
        )
        .await?;
        tx.commit().await?;
        Ok(())
    }

    /// Forget all search history on this device.
    pub async fn clear_search_history(&self) -> Result<(), CatalogError> {
        let _author = self.lock_author().await;
        self.inner
            .connection
            .execute("DELETE FROM search_history", ())
            .await?;
        Ok(())
    }

    async fn hydrate_search_results(
        &self,
        hits: Vec<SearchItem>,
    ) -> Result<Vec<SearchResult>, CatalogError> {
        if hits.is_empty() {
            return Ok(Vec::new());
        }

        let mut track_ids = Vec::new();
        let mut album_ids = Vec::new();
        let mut artist_ids = Vec::new();
        for hit in &hits {
            match hit {
                SearchItem::Track(id) => track_ids.push(id.0.clone()),
                SearchItem::Album(id) => album_ids.push(id.0.clone()),
                SearchItem::Artist(id) => artist_ids.push(id.0.clone()),
            }
        }

        let blank_album = crate::grouping::blank_name("album");
        let track_prefix = format!(
            "SELECT id, title, album_id, \
                    CASE WHEN album IS NOT NULL AND NOT ({blank_album}) THEN album END, \
                    duration_seconds, cover_blob_id, blob_id, {} \
             FROM tracks WHERE id IN",
            crate::util::track_artist_columns("tracks")
        );
        let mut tracks = self
            .rows_by_id(&track_prefix, &track_ids, |row| {
                let id = TrackId(row.get(0)?);
                let blob: String = row.get(6)?;
                Ok((
                    id.clone(),
                    FoundTrack {
                        id,
                        title: row.get(1)?,
                        artists: read_track_artists(row, 7)?,
                        album_id: AlbumId(row.get(2)?),
                        album: row.get(3)?,
                        duration_seconds: i64_to_u32(row.get(4)?, "duration_seconds")?,
                        cover_art: option_blob(row.get(5)?)?,
                        blob_id: BlobId::parse_text(&blob).map_err(invalid_id)?,
                    },
                ))
            })
            .await?;

        let covers = if album_ids.is_empty() {
            HashMap::new()
        } else {
            self.album_covers(album_ids.clone()).await?
        };
        let mut albums = self
            .rows_by_id(
                "SELECT id, title, artist, year FROM albums WHERE id IN",
                &album_ids,
                |row| {
                    let raw: String = row.get(0)?;
                    let cover_art = covers.get(&raw).map(|(blob, _)| *blob);
                    let id = AlbumId(raw);
                    Ok((
                        id.clone(),
                        FoundAlbum {
                            id,
                            title: row.get(1)?,
                            artist: row.get(2)?,
                            year: row
                                .get::<Option<i64>>(3)?
                                .map(|y| i64_to_u32(y, "year"))
                                .transpose()?,
                            cover_art,
                        },
                    ))
                },
            )
            .await?;

        let mut artists = self
            .rows_by_id(
                "SELECT id, name FROM artists WHERE id IN",
                &artist_ids,
                |row| {
                    let id = ArtistId(row.get(0)?);
                    Ok((
                        id.clone(),
                        FoundArtist {
                            id,
                            name: row.get(1)?,
                        },
                    ))
                },
            )
            .await?;

        let mut results = Vec::with_capacity(hits.len());
        for hit in hits {
            match hit {
                SearchItem::Track(id) => {
                    if let Some(track) = tracks.remove(&id) {
                        results.push(SearchResult::Track(track));
                    }
                }
                SearchItem::Album(id) => {
                    if let Some(album) = albums.remove(&id) {
                        results.push(SearchResult::Album(album));
                    }
                }
                SearchItem::Artist(id) => {
                    if let Some(artist) = artists.remove(&id) {
                        results.push(SearchResult::Artist(artist));
                    }
                }
            }
        }
        Ok(results)
    }

    async fn rows_by_id<K, V>(
        &self,
        sql_prefix: &str,
        ids: &[String],
        read: impl Fn(&turso::Row) -> Result<(K, V), CatalogError>,
    ) -> Result<HashMap<K, V>, CatalogError>
    where
        K: Eq + std::hash::Hash,
    {
        let mut out = HashMap::with_capacity(ids.len());
        for chunk in ids.chunks(400) {
            let placeholders = vec!["?"; chunk.len()].join(", ");
            let sql = format!("{sql_prefix} ({placeholders})");
            let mut rows = self
                .inner
                .readers
                .query(&sql, params_from_iter(chunk.to_vec()))
                .await?;
            while let Some(row) = rows.next().await? {
                let (key, value) = read(&row)?;
                out.insert(key, value);
            }
        }
        Ok(out)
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

    /// The number of artists `artists` lists for this filter, without
    /// pagination.
    pub async fn count_artists(&self, filter: &TrackFilter) -> Result<usize, CatalogError> {
        self.count(query_sql::artist_count_query(filter)?).await
    }

    /// Rail ticks and neighbouring rows from the tracks listing (ADR 0012).
    pub async fn track_rail(
        &self,
        filter: &TrackFilter,
        sort: &[TrackSortOrder],
        sample: RailSampling,
    ) -> Result<Vec<RailSample>, CatalogError> {
        let (query, number) = query_sql::track_rail_query(filter, sort, sample)?;
        self.rail(query, number).await
    }

    /// The rail of the albums listing, as [`Self::track_rail`].
    pub async fn album_rail(
        &self,
        filter: &TrackFilter,
        sort: &[AlbumSortOrder],
        sample: RailSampling,
    ) -> Result<Vec<RailSample>, CatalogError> {
        let (query, number) = query_sql::album_rail_query(filter, sort, sample)?;
        self.rail(query, number).await
    }

    /// The rail of the artists listing, as [`Self::track_rail`].
    pub async fn artist_rail(
        &self,
        filter: &TrackFilter,
        sample: RailSampling,
    ) -> Result<Vec<RailSample>, CatalogError> {
        let (query, number) = query_sql::artist_rail_query(filter, sample)?;
        self.rail(query, number).await
    }

    async fn rail(
        &self,
        query: query_sql::SqlQuery,
        number: query_sql::TickNumber,
    ) -> Result<Vec<RailSample>, CatalogError> {
        let mut rows = self
            .inner
            .readers
            .query_maybe_cached(&query.sql, params_from_iter(query.params), query.cacheable)
            .await?;
        let mut samples = Vec::new();
        while let Some(row) = rows.next().await? {
            samples.push(RailSample {
                index: row.get::<i64>(2)? as usize,
                id: row.get(1)?,
                label: match row.get_value(0)? {
                    turso::Value::Text(text) => Some(SortValue::Text(text)),
                    turso::Value::Integer(value) => Some(number(value)),
                    _ => None,
                },
            });
        }
        Ok(samples)
    }

    /// Total known duration and local audio bytes of tracks matching `filter`.
    pub async fn listing_totals(
        &self,
        filter: &TrackFilter,
    ) -> Result<ListingTotals, CatalogError> {
        let query = query_sql::listing_totals_query(filter)?;
        let mut rows = self
            .inner
            .readers
            .query_maybe_cached(&query.sql, params_from_iter(query.params), query.cacheable)
            .await?;
        let Some(row) = rows.next().await? else {
            return Ok(ListingTotals::default());
        };
        Ok(ListingTotals {
            duration_seconds: row.get::<i64>(0)? as u64,
            downloaded_bytes: row.get::<i64>(1)? as u64,
        })
    }

    /// Track count and listing totals in one query.
    pub async fn track_listing_summary(
        &self,
        filter: &TrackFilter,
    ) -> Result<(usize, ListingTotals), CatalogError> {
        self.listing_summary(query_sql::track_listing_summary_query(filter)?)
            .await
    }

    /// Album count and listing totals in one query.
    pub async fn album_listing_summary(
        &self,
        filter: &TrackFilter,
    ) -> Result<(usize, ListingTotals), CatalogError> {
        self.listing_summary(query_sql::album_listing_summary_query(filter)?)
            .await
    }

    async fn listing_summary(
        &self,
        query: query_sql::SqlQuery,
    ) -> Result<(usize, ListingTotals), CatalogError> {
        let mut rows = self
            .inner
            .readers
            .query_maybe_cached(&query.sql, params_from_iter(query.params), query.cacheable)
            .await?;
        let Some(row) = rows.next().await? else {
            return Ok((0, ListingTotals::default()));
        };
        Ok((
            row.get::<i64>(0)?.max(0) as usize,
            ListingTotals {
                duration_seconds: row.get::<i64>(1)?.max(0) as u64,
                downloaded_bytes: row.get::<i64>(2)?.max(0) as u64,
            },
        ))
    }

    /// Runs a `SELECT COUNT(...)` query.
    async fn count(&self, query: query_sql::SqlQuery) -> Result<usize, CatalogError> {
        let mut rows = self
            .inner
            .readers
            .query_maybe_cached(&query.sql, params_from_iter(query.params), query.cacheable)
            .await?;
        let Some(row) = rows.next().await? else {
            return Ok(0);
        };
        let count: i64 = row.get(0)?;
        Ok(count.max(0) as usize)
    }

    pub async fn albums(&self, query: AlbumQuery) -> Result<Vec<Album>, CatalogError> {
        self.albums_where(None, query.limit, query.offset).await
    }

    /// The album with `id`, as [`Self::albums`] reads it; `None` when the
    /// id is unknown.
    pub async fn album(&self, id: &AlbumId) -> Result<Option<Album>, CatalogError> {
        Ok(self
            .albums_where(Some(id), None, None)
            .await?
            .into_iter()
            .next())
    }

    async fn albums_where(
        &self,
        id: Option<&AlbumId>,
        limit: Option<u32>,
        offset: Option<u32>,
    ) -> Result<Vec<Album>, CatalogError> {
        let mut sql = String::from("SELECT id, title, artist_id, artist, year FROM albums");
        let mut values = Vec::new();
        if let Some(id) = id {
            sql.push_str(" WHERE id = ?");
            values.push(turso::Value::Text(id.0.clone()));
        }
        sql.push_str(" ORDER BY title COLLATE NOCASE ASC, id ASC");
        append_limit_offset(&mut sql, &mut values, limit, offset);
        let mut rows = self
            .inner
            .readers
            .query(&sql, params_from_iter(values))
            .await?;
        let mut albums = Vec::new();
        while let Some(row) = rows.next().await? {
            albums.push(Album {
                id: AlbumId(row.get(0)?),
                title: row.get(1)?,
                artist_id: option_id(row.get::<Option<String>>(2)?),
                artist: row.get::<Option<String>>(3)?.unwrap_or_default(),
                year: row.get::<Option<i64>>(4)?.map(|year| year as i32),
                cover_art: None,
            });
        }
        drop(rows);
        let ids: Vec<String> = albums.iter().map(|album| album.id.0.clone()).collect();
        let mut covers = self.album_covers(ids).await?;
        for album in &mut albums {
            album.cover_art = covers.remove(&album.id.0).map(|(blob, _)| blob);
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
            .readers
            .query_maybe_cached(&sql.sql, params_from_iter(sql.params), sql.cacheable)
            .await?;
        let mut groups = Vec::new();
        while let Some(row) = rows.next().await? {
            groups.push(album_group_from_row(&row)?);
        }
        drop(rows);
        self.with_covers(groups).await
    }

    /// Album groups together with their file counts, reusing the `albums` view
    /// read when no downloads are active.
    pub async fn album_groups_with_files(
        &self,
        query: AlbumGroupQuery,
    ) -> Result<Vec<(AlbumGroup, crate::types::CollectionFiles)>, CatalogError> {
        let sql = query_sql::album_groups_with_files_query(
            &query.track_filter,
            &query.sort,
            query.limit,
            query.offset,
        )?;
        let mut rows = self
            .inner
            .readers
            .query_maybe_cached(&sql.sql, params_from_iter(sql.params), sql.cacheable)
            .await?;
        let mut out = Vec::new();
        while let Some(row) = rows.next().await? {
            let group = album_group_from_row(&row)?;
            let files = crate::types::CollectionFiles {
                tracks: row.get::<Option<i64>>(8)?.unwrap_or(0).max(0) as u32,
                local: row.get::<Option<i64>>(9)?.unwrap_or(0).max(0) as u32,
                downloading: 0,
                pending: 0,
                bytes: row.get::<Option<i64>>(10)?.unwrap_or(0).max(0) as u64,
                local_bytes: row.get::<Option<i64>>(11)?.unwrap_or(0).max(0) as u64,
            };
            out.push((group, files));
        }
        drop(rows);
        if out.is_empty() {
            return Ok(out);
        }
        let ids: Vec<String> = out.iter().map(|(g, _)| g.album_id.0.clone()).collect();
        let (mut covers, active_transfers) =
            tokio::try_join!(self.album_covers(ids), self.has_active_transfers())?;
        for (group, _) in &mut out {
            group.cover_art = covers.remove(&group.album_id.0).map(|(blob, _)| blob);
        }
        if active_transfers {
            let album_ids: Vec<AlbumId> = out.iter().map(|(g, _)| g.album_id.clone()).collect();
            let mut active = self.album_files(&album_ids).await?;
            for (group, files) in &mut out {
                if let Some(updated) = active.remove(&group.album_id) {
                    *files = updated;
                }
            }
        }
        Ok(out)
    }

    /// The `limit` albums whose first track was imported last, the newest
    /// first, with when that was (milliseconds since the epoch).
    pub async fn recent_albums(&self, limit: u32) -> Result<Vec<(AlbumGroup, i64)>, CatalogError> {
        let mut rows = self
            .inner
            .readers
            .query(
                &format!(
                    "{}, albums.created_at_ms FROM albums \
                     ORDER BY albums.created_at_ms DESC, albums.id LIMIT ?",
                    query_sql::ALBUM_GROUP_COLUMNS
                ),
                [i64::from(limit)],
            )
            .await?;
        let mut albums = Vec::<(AlbumGroup, i64)>::new();
        while let Some(row) = rows.next().await? {
            albums.push((album_group_from_row(&row)?, row.get(8)?));
        }
        drop(rows);
        let (groups, added): (Vec<_>, Vec<_>) = albums.into_iter().unzip();
        Ok(self
            .with_covers(groups)
            .await?
            .into_iter()
            .zip(added)
            .collect())
    }

    /// Albums listened to as much as `min_plays` plays of the whole album
    /// (listens of all its tracks, at least `min_plays` per track on
    /// average), none of their tracks played since `before_ms`: the most
    /// listened first, each with its last play (milliseconds since the
    /// epoch).
    pub async fn forgotten_albums(
        &self,
        before_ms: i64,
        min_plays: i64,
        limit: u32,
    ) -> Result<Vec<(AlbumGroup, i64)>, CatalogError> {
        let mut rows = self
            .inner
            .readers
            .query(
                &format!(
                    "{}, listened.last_ms FROM ( \
                       SELECT t.album_id, COUNT(*) AS listens, MAX(p.at_ms) AS last_ms \
                       FROM plays p JOIN tracks t ON t.id = p.track_id \
                       GROUP BY t.album_id HAVING MAX(p.at_ms) < ?1 \
                     ) listened JOIN albums ON albums.id = listened.album_id \
                     WHERE listened.listens >= ?2 * albums.tracks \
                     ORDER BY listened.listens DESC, albums.id LIMIT ?3",
                    query_sql::ALBUM_GROUP_COLUMNS
                ),
                [before_ms, min_plays, i64::from(limit)],
            )
            .await?;
        let mut albums = Vec::<(AlbumGroup, i64)>::new();
        while let Some(row) = rows.next().await? {
            albums.push((album_group_from_row(&row)?, row.get(8)?));
        }
        drop(rows);
        let (groups, last_played): (Vec<_>, Vec<_>) = albums.into_iter().unzip();
        Ok(self
            .with_covers(groups)
            .await?
            .into_iter()
            .zip(last_played)
            .collect())
    }

    async fn with_covers(
        &self,
        mut groups: Vec<AlbumGroup>,
    ) -> Result<Vec<AlbumGroup>, CatalogError> {
        let ids: Vec<String> = groups
            .iter()
            .map(|group| group.album_id.0.clone())
            .collect();
        let mut covers = self.album_covers(ids).await?;
        for group in &mut groups {
            group.cover_art = covers.remove(&group.album_id.0).map(|(blob, _)| blob);
        }
        Ok(groups)
    }

    /// Explicit photos keyed by the same derived id as the artists view.
    pub async fn artist_images_by_ids(
        &self,
        ids: &[ArtistId],
    ) -> Result<HashMap<ArtistId, ArtistImages>, CatalogError> {
        let mut images = HashMap::new();
        for chunk in ids.chunks(400) {
            let placeholders = vec!["?"; chunk.len()].join(", ");
            let sql = format!(
                "SELECT artist_id, image_blob_id, banner_blob_id FROM artist_images
                WHERE (image_blob_id IS NOT NULL OR banner_blob_id IS NOT NULL)
                  AND artist_id IN ({placeholders})"
            );
            let keys: Vec<String> = chunk.iter().map(|id| id.0.clone()).collect();
            let mut rows = self
                .inner
                .readers
                .query(&sql, params_from_iter(keys))
                .await?;
            while let Some(row) = rows.next().await? {
                let image = option_blob(row.get(1)?)?;
                let banner = option_blob(row.get(2)?)?;
                images.insert(ArtistId(row.get(0)?), ArtistImages { image, banner });
            }
        }
        Ok(images)
    }

    /// Named artists with a default photo or a banner, in browsing order.
    pub async fn artists_with_images(&self) -> Result<Vec<(Artist, ArtistImages)>, CatalogError> {
        let mut rows = self
            .inner
            .readers
            .query(
                "SELECT artists.id, artists.name, artists.sort_name, \
                        artist_images.image_blob_id, artist_images.banner_blob_id \
                 FROM artist_images JOIN artists ON artists.id = artist_images.artist_id \
                 WHERE artists.id != ?1 \
                   AND (artist_images.image_blob_id IS NOT NULL \
                        OR artist_images.banner_blob_id IS NOT NULL) \
                 ORDER BY artists.sort_name ASC, artists.id ASC",
                [crate::grouping::UNKNOWN_ARTIST_ID],
            )
            .await?;
        let mut artists = Vec::new();
        while let Some(row) = rows.next().await? {
            let artist = Artist {
                id: ArtistId(row.get(0)?),
                name: row.get(1)?,
                sort_name: row.get(2)?,
            };
            let images = ArtistImages {
                image: option_blob(row.get(3)?)?,
                banner: option_blob(row.get(4)?)?,
            };
            artists.push((artist, images));
        }
        Ok(artists)
    }

    /// Named artists that do not yet have a default photo, in browsing order.
    pub async fn artists_missing_image(&self) -> Result<Vec<Artist>, CatalogError> {
        let mut rows = self
            .inner
            .readers
            .query(
                "SELECT artists.id, artists.name, artists.sort_name FROM artists \
                 LEFT JOIN artist_images ON artist_images.artist_id = artists.id \
                 WHERE artists.id != ?1 AND artist_images.image_blob_id IS NULL \
                 ORDER BY artists.sort_name ASC, artists.id ASC",
                [crate::grouping::UNKNOWN_ARTIST_ID],
            )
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

    /// The most recent cover for each artist, looking up track and album credits
    /// through their respective indexes.
    pub async fn artist_covers_by_ids(
        &self,
        ids: &[ArtistId],
    ) -> Result<HashMap<ArtistId, BlobId>, CatalogError> {
        let mut covers = HashMap::new();
        // Each slot and the album artist, one index search each.
        let credits = (1..=MAX_TRACK_ARTISTS)
            .map(|n| format!("{} = wanted.artist", grouping::slot("artist_id", n)))
            .chain(["album_artist_id = wanted.artist".to_owned()])
            .map(|condition| {
                format!(
                    "SELECT cover_blob_id, year, album_id, disc_number, track_number, id
                     FROM tracks WHERE {condition} AND cover_blob_id IS NOT NULL"
                )
            })
            .collect::<Vec<_>>()
            .join(" UNION ALL ");
        for chunk in ids.chunks(400) {
            let placeholders = vec!["(?)"; chunk.len()].join(", ");
            let sql = format!(
                "WITH wanted(artist) AS (VALUES {placeholders})
                 SELECT artist, (
                    SELECT cover_blob_id FROM ({credits})
                    ORDER BY year DESC, album_id, disc_number, track_number, id LIMIT 1
                 ) FROM wanted"
            );
            let mut rows = self
                .inner
                .readers
                .query(
                    &sql,
                    params_from_iter(chunk.iter().map(|id| id.0.clone()).collect::<Vec<_>>()),
                )
                .await?;
            while let Some(row) = rows.next().await? {
                if let Some(cover) = option_blob(row.get(1)?)? {
                    covers.insert(ArtistId(row.get(0)?), cover);
                }
            }
        }
        Ok(covers)
    }

    /// The play intents (`RecordPlayIntent`) whose album, artist or tag
    /// still exists, the most recent first, with when each was played.
    /// A renamed album leaves its old intent behind, with no album to show.
    pub async fn recent_play_intents(
        &self,
        limit: u32,
    ) -> Result<Vec<(PlaySource, i64)>, CatalogError> {
        let mut rows = self
            .inner
            .readers
            .query(
                &format!(
                    r#"SELECT kind, id, last_played_ms FROM play_intents
                   WHERE CASE kind
                       WHEN 'album' THEN EXISTS (SELECT 1 FROM tracks WHERE tracks.album_id = play_intents.id)
                       WHEN 'artist' THEN EXISTS (SELECT 1 FROM tracks WHERE {} OR tracks.album_artist_id = play_intents.id)
                       ELSE EXISTS (SELECT 1 FROM tags WHERE tags.id = play_intents.id)
                   END
                   ORDER BY last_played_ms DESC, kind, id LIMIT ?"#,
                    grouping::names_artist_eq("tracks", "play_intents.id")
                ),
                [i64::from(limit)],
            )
            .await?;
        let mut intents = Vec::new();
        while let Some(row) = rows.next().await? {
            let kind: String = row.get(0)?;
            let id: String = row.get(1)?;
            let source = match kind.as_str() {
                "album" => PlaySource::Album(AlbumId(id)),
                "artist" => PlaySource::Artist(ArtistId(id)),
                _ => PlaySource::Tag(tag_op_id(&TagId(id))?),
            };
            intents.push((source, row.get(2)?));
        }
        Ok(intents)
    }

    /// Artists named, as track or album artist, on a track matching the
    /// query's filter.
    pub async fn artists(&self, query: ArtistQuery) -> Result<Vec<Artist>, CatalogError> {
        self.artists_where(None, &query.filter, query.limit, query.offset)
            .await
    }

    /// The artist with `id`, as [`Self::artists`] reads it; `None` when the
    /// id is unknown.
    pub async fn artist(&self, id: &ArtistId) -> Result<Option<Artist>, CatalogError> {
        Ok(self
            .artists_where(Some(id), &TrackFilter::All, None, None)
            .await?
            .into_iter()
            .next())
    }

    async fn artists_where(
        &self,
        id: Option<&ArtistId>,
        filter: &TrackFilter,
        limit: Option<u32>,
        offset: Option<u32>,
    ) -> Result<Vec<Artist>, CatalogError> {
        let mut sql = String::from("SELECT id, name, sort_name FROM artists");
        let mut values = Vec::new();
        let mut conditions = Vec::new();
        if let Some(matching) = query_sql::matching_artists_condition(filter)? {
            values = matching.params;
            conditions.push(matching.sql);
        }
        if id.is_some() {
            conditions.push("id = ?".to_owned());
        }
        if !conditions.is_empty() {
            sql.push_str(" WHERE ");
            sql.push_str(&conditions.join(" AND "));
        }
        if let Some(id) = id {
            values.push(turso::Value::Text(id.0.clone()));
        }
        sql.push_str(&format!(" ORDER BY {}", query_sql::ARTIST_ORDER_FIELDS));
        append_limit_offset(&mut sql, &mut values, limit, offset);
        let mut rows = self
            .inner
            .readers
            .query_maybe_cached(
                &sql,
                params_from_iter(values),
                query_sql::is_cacheable_filter(filter),
            )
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
        let mut sql = String::from(
            "SELECT id, name, display_name, description, image_blob_id, image_size FROM tags
             ORDER BY last_used DESC, display_name COLLATE NOCASE, id",
        );
        let mut values = Vec::new();
        append_limit_offset(&mut sql, &mut values, query.limit, query.offset);
        let mut rows = self
            .inner
            .readers
            .query(&sql, params_from_iter(values))
            .await?;
        let mut tags = Vec::new();
        while let Some(row) = rows.next().await? {
            tags.push(tag_from_row(&row)?);
        }
        Ok(tags)
    }

    pub async fn tags_by_ids(&self, ids: &[TagId]) -> Result<HashMap<TagId, Tag>, CatalogError> {
        let ids = ids.iter().map(|id| id.0.clone()).collect::<Vec<_>>();
        self.rows_by_id(
            "SELECT id, name, display_name, description, image_blob_id, image_size FROM tags WHERE id IN",
            &ids,
            |row| {
                let tag = tag_from_row(row)?;
                Ok((tag.id.clone(), tag))
            },
        ).await
    }

    pub async fn albums_by_ids(
        &self,
        ids: &[AlbumId],
    ) -> Result<HashMap<AlbumId, AlbumGroup>, CatalogError> {
        let ids = ids.iter().map(|id| id.0.clone()).collect::<Vec<_>>();
        let mut groups = self
            .rows_by_id(
                &format!(
                    "{} FROM albums WHERE albums.id IN",
                    query_sql::ALBUM_GROUP_COLUMNS
                ),
                &ids,
                |row| {
                    let album = album_group_from_row(row)?;
                    Ok((album.album_id.clone(), album))
                },
            )
            .await?;
        for (id, (cover, _)) in self.album_covers(ids).await? {
            if let Some(album) = groups.get_mut(&AlbumId(id)) {
                album.cover_art = Some(cover);
            }
        }
        Ok(groups)
    }

    pub async fn artists_by_ids(
        &self,
        ids: &[ArtistId],
    ) -> Result<HashMap<ArtistId, Artist>, CatalogError> {
        let ids = ids.iter().map(|id| id.0.clone()).collect::<Vec<_>>();
        self.rows_by_id(
            "SELECT id, name, sort_name FROM artists WHERE id IN",
            &ids,
            |row| {
                let artist = Artist {
                    id: ArtistId(row.get(0)?),
                    name: row.get(1)?,
                    sort_name: row.get(2)?,
                };
                Ok((artist.id.clone(), artist))
            },
        )
        .await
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
        let mut author = self.lock_author().await;
        // Enforce lifetime device capacity so vector clocks never exceed MAX_DEVICES.
        let mut count_rows = self
            .inner
            .connection
            .query(
                "SELECT COUNT(*), EXISTS(SELECT 1 FROM devices WHERE id = ?1) FROM devices",
                [log::device_to_sql(device)],
            )
            .await?;
        if let Some(row) = count_rows.next().await? {
            let total = row.get::<i64>(0)? as usize;
            let exists = row.get::<i64>(1)? != 0;
            if !exists && total >= ops::MAX_DEVICES {
                return Err(CatalogError::InvalidInput(format!(
                    "library already has the maximum of {} device memberships",
                    ops::MAX_DEVICES
                )));
            }
        }
        drop(count_rows);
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

    pub async fn describe_device(
        &self,
        device: DeviceId,
        name: impl Into<String>,
        platform: ops::DevicePlatform,
    ) -> Result<(), CatalogError> {
        self.write(vec![OperationKind::DescribeDevice {
            device,
            name: name.into(),
            platform,
        }])
        .await
        .map(drop)
    }

    /// End this membership without changing the library credential.
    pub async fn remove_device(&self, device: DeviceId) -> Result<(), CatalogError> {
        self.write(vec![OperationKind::RemoveDevice { device }])
            .await
            .map(drop)
    }

    /// Persist the creation credential, or the identical credential from pairing.
    /// It is immutable; subsequent calls with a different secret are refused.
    pub async fn initialize_discovery_secret(
        &self,
        secret: DiscoverySecret,
    ) -> Result<(), CatalogError> {
        let mut author = self.lock_author().await;
        if let Some(existing) = self.discovery_secret().await? {
            return if existing == secret {
                Ok(())
            } else {
                Err(CatalogError::Database(
                    "library credential is immutable".into(),
                ))
            };
        }
        self.write_locked(
            &mut author,
            Timestamp(now_ms()),
            vec![OperationKind::InitializeDiscoverySecret { secret }],
        )
        .await
        .map(drop)
    }

    /// The library's discovery secret, if one was set.
    pub async fn discovery_secret(&self) -> Result<Option<DiscoverySecret>, CatalogError> {
        let Some(row) = schema::DiscoverySecret::filter_by_id(1)
            .first()
            .exec(&mut self.inner.models.clone())
            .await?
        else {
            return Ok(None);
        };
        let secret = row
            .secret
            .try_into()
            .map_err(|_| CatalogError::Database("discovery secret of the wrong size".to_owned()))?;
        Ok(Some(DiscoverySecret(secret)))
    }

    /// Keys with removed memberships and no active membership (re-pairing).
    pub async fn removed_keys(&self) -> Result<Vec<DeviceKey>, CatalogError> {
        let mut rows = self.inner.readers.query(
            "SELECT DISTINCT key FROM devices WHERE removed = 1 AND key NOT IN (SELECT key FROM devices WHERE removed = 0)", ()
        ).await?;
        let mut keys = Vec::new();
        while let Some(row) = rows.next().await? {
            let bytes: Vec<u8> = row.get(0)?;
            let key = bytes
                .try_into()
                .map_err(|_| CatalogError::Database("bad device key".into()))?;
            keys.push(DeviceKey(key));
        }
        Ok(keys)
    }

    /// The members of the library, by name.
    pub async fn devices(&self) -> Result<Vec<Device>, CatalogError> {
        let mut rows = self
            .inner
            .readers
            .query(
                "SELECT id, key, name, platform FROM devices WHERE removed = 0 ORDER BY name COLLATE NOCASE, id",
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

    /// Set or empty a tag's name, description or image, unless it already has
    /// that value. Whether an operation was written.
    pub async fn edit_tag_field(&self, tag: &TagId, value: TagValue) -> Result<bool, CatalogError> {
        let value = match value {
            TagValue::Description(Some(text)) if text.trim().is_empty() => {
                TagValue::Description(None)
            }
            other => other,
        };
        let mut author = self.lock_author().await;
        let current = self
            .tag(tag)
            .await?
            .ok_or_else(|| CatalogError::InvalidInput("Tag no longer exists".into()))?;
        let unchanged = match &value {
            TagValue::Name(name) => current.name == *name,
            TagValue::Description(text) => current.description == *text,
            TagValue::Image(cover) => current.image == (cover.blob, cover.size),
        };
        if unchanged {
            return Ok(false);
        }
        let tag = tag_op_id(tag)?;
        let kind = OperationKind::SetTagField { tag, value };
        self.write_locked(&mut author, Timestamp(now_ms()), vec![kind])
            .await?;
        Ok(true)
    }

    pub async fn tag(&self, id: &TagId) -> Result<Option<Tag>, CatalogError> {
        let Some(row) = schema::Tag::filter_by_id(&id.0)
            .first()
            .exec(&mut self.inner.models.clone())
            .await?
        else {
            return Ok(None);
        };
        Ok(Some(Tag {
            id: TagId(row.id),
            name: row.name,
            display_name: row.display_name,
            description: row.description,
            image: (
                BlobId::parse_text(&row.image_blob_id).map_err(invalid_id)?,
                row.image_size as u64,
            ),
        }))
    }
}

/// An album group, without its cover, from `query_sql::ALBUM_GROUP_COLUMNS`.
fn tag_from_row(row: &turso::Row) -> Result<Tag, CatalogError> {
    Ok(Tag {
        id: TagId(row.get(0)?),
        name: row.get(1)?,
        display_name: row.get(2)?,
        description: row.get(3)?,
        image: (
            BlobId::parse_text(&row.get::<String>(4)?).map_err(invalid_id)?,
            row.get::<i64>(5)? as u64,
        ),
    })
}

fn album_group_from_row(row: &turso::Row) -> Result<AlbumGroup, CatalogError> {
    let duration: Option<i64> = row.get(6)?;
    Ok(AlbumGroup {
        album_id: AlbumId(row.get(0)?),
        title: row.get(1)?,
        artist_id: option_id(row.get::<Option<String>>(2)?),
        artist_name: row.get(3)?,
        year: row.get::<Option<i64>>(4)?.map(|year| year as i32),
        cover_art: None,
        track_count: i64_to_u32(row.get(5)?, "track_count")?,
        total_duration_seconds: duration
            .map(|value| i64_to_u32(value, "duration"))
            .transpose()?,
        artist_sort: row.get::<Option<String>>(7)?.unwrap_or_default(),
    })
}

/// A device from the columns `id, key, name, platform`.
fn device_from_row(row: &turso::Row) -> Result<Device, CatalogError> {
    let key: Vec<u8> = row.get(1)?;
    let key = <[u8; 33]>::try_from(key.as_slice())
        .map_err(|_| CatalogError::Database("device key of the wrong size".to_owned()))?;
    let platform = row
        .get::<Option<i64>>(3)?
        .map(|code| {
            u8::try_from(code)
                .ok()
                .and_then(ops::DevicePlatform::from_code)
                .ok_or_else(|| CatalogError::Database(format!("invalid device platform: {code}")))
        })
        .transpose()?;
    Ok(Device {
        platform,
        id: log::device_from_sql(row.get(0)?),
        key: DeviceKey(key),
        name: row.get(2)?,
    })
}

/// The connection for writes, and the pool for reads. (Also for `:memory:`:
/// the connections of a database share its content.)
async fn connect(
    path: &Path,
    bulk_recovery: BulkRecovery,
) -> Result<(Connection, Readers, toasty::Db), CatalogError> {
    let path = path
        .to_str()
        .ok_or_else(|| CatalogError::Database(format!("not a UTF-8 path: {}", path.display())))?;
    let database = Builder::new_local(path)
        .experimental_materialized_views(true)
        .experimental_index_method(true)
        .build()
        .await?;
    let writer = database.connect()?;
    writer.busy_timeout(BUSY_TIMEOUT)?;
    let reader = database.connect()?;
    reader.busy_timeout(BUSY_TIMEOUT)?;
    let models = schema::attach(Arc::new(reader)).await?;
    Ok((writer, Readers::new(database, bulk_recovery), models))
}

async fn set_synchronous(connection: &Connection, mode: &str) -> Result<(), CatalogError> {
    connection
        .execute(&format!("PRAGMA synchronous = {mode}"), ())
        .await?;
    Ok(())
}

/// This copy's device, from its membership.
async fn local_device(connection: &Connection) -> Result<DeviceId, CatalogError> {
    let mut rows = connection
        .query("SELECT id FROM devices WHERE local = 1", ())
        .await?;
    let row = rows
        .next()
        .await?
        .ok_or_else(|| CatalogError::NotFound("this device's membership".to_owned()))?;
    Ok(log::device_from_sql(row.get(0)?))
}

/// Keep the destination's photos on a merge. A credit added since the
/// rename form opened still belongs to the source artist and keeps its photos.
async fn renamed_artist_image(
    connection: &Connection,
    source: ArtistId,
    destination: ArtistId,
) -> Result<Vec<OperationKind>, CatalogError> {
    let mut rows = connection
        .query(
            "SELECT image_blob_id, image_size, banner_blob_id, banner_size FROM artist_images
             WHERE artist_id = ?1
               AND (image_blob_id IS NOT NULL OR banner_blob_id IS NOT NULL)",
            [source.0.as_str()],
        )
        .await?;
    let Some(row) = rows.next().await? else {
        return Ok(Vec::new());
    };
    let source_image = match (row.get::<Option<String>>(0)?, row.get::<Option<i64>>(1)?) {
        (Some(blob), Some(size)) => Some(ops::Cover {
            blob: BlobId::parse_text(&blob).map_err(invalid_id)?,
            size: size as u64,
        }),
        _ => None,
    };
    let source_banner = match (row.get::<Option<String>>(2)?, row.get::<Option<i64>>(3)?) {
        (Some(blob), Some(size)) => Some(ops::Cover {
            blob: BlobId::parse_text(&blob).map_err(invalid_id)?,
            size: size as u64,
        }),
        _ => None,
    };
    drop(rows);

    let mut dest_rows = connection
        .query(
            "SELECT image_blob_id, banner_blob_id FROM artist_images WHERE artist_id = ?1",
            [destination.0.as_str()],
        )
        .await?;
    let (dest_has_image, dest_has_banner) = match dest_rows.next().await? {
        Some(row) => (
            row.get::<Option<String>>(0)?.is_some(),
            row.get::<Option<String>>(1)?.is_some(),
        ),
        None => (false, false),
    };
    drop(dest_rows);

    let clear_source = !artist_has_credits(connection, &source).await?;
    let mut kinds = Vec::new();
    if let Some(image) = source_image {
        if !dest_has_image {
            kinds.push(OperationKind::SetArtistField {
                artist: destination.clone(),
                value: ArtistValue::Image(Some(image)),
            });
        }
        if clear_source {
            kinds.push(OperationKind::SetArtistField {
                artist: source.clone(),
                value: ArtistValue::Image(None),
            });
        }
    }
    if let Some(banner) = source_banner {
        if !dest_has_banner {
            kinds.push(OperationKind::SetArtistField {
                artist: destination,
                value: ArtistValue::Banner(Some(banner)),
            });
        }
        if clear_source {
            kinds.push(OperationKind::SetArtistField {
                artist: source,
                value: ArtistValue::Banner(None),
            });
        }
    }
    Ok(kinds)
}

fn normalize_track_value(value: TrackValue) -> TrackValue {
    let clean = |text: Option<String>| text.filter(|s| !s.trim().is_empty());
    match value {
        TrackValue::Album(text) => TrackValue::Album(clean(text)),
        TrackValue::AlbumArtist(text) => TrackValue::AlbumArtist(clean(text)),
        TrackValue::AlbumArtistSortName(text) => TrackValue::AlbumArtistSortName(clean(text)),
        other => other,
    }
}

async fn artist_has_credits(
    connection: &Connection,
    artist: &ArtistId,
) -> Result<bool, CatalogError> {
    let mut rows = connection
        .query(
            &format!(
                "SELECT 1 FROM tracks WHERE {} OR album_artist_id = ?1 LIMIT 1",
                grouping::names_artist_eq("tracks", "?1")
            ),
            [artist.0.as_str()],
        )
        .await?;
    Ok(rows.next().await?.is_some())
}

/// A local user action may only target a live track, tag or device.
async fn check_live_targets(
    connection: &Connection,
    operation: &Operation,
) -> Result<(), CatalogError> {
    if let OperationKind::DescribeDevice { device, .. } | OperationKind::RemoveDevice { device } =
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
    if let OperationKind::SetArtistField {
        artist,
        value: ArtistValue::Image(Some(_)) | ArtistValue::Banner(Some(_)),
    } = &operation.kind
        && !artist_has_credits(connection, artist).await?
    {
        return Err(CatalogError::NotFound(format!("artist {}", artist.0)));
    }
    let (tracks, tag): (Vec<ops::TrackId>, Option<ops::TagId>) = match &operation.kind {
        OperationKind::RecordDuel { left, right, .. } => (vec![*left, *right], None),
        OperationKind::SetTrackField { track, .. } | OperationKind::RecordPlay { track, .. } => {
            (vec![*track], None)
        }
        OperationKind::DeleteTrack { tracks } => (tracks.clone(), None),
        OperationKind::SetTagField { tag, .. } | OperationKind::DeleteTag { tag } => {
            (Vec::new(), Some(*tag))
        }
        OperationKind::AddTagToTrack { tag, entries } => (
            entries.iter().map(|(track, _)| *track).collect(),
            Some(*tag),
        ),
        OperationKind::MoveTrackInTag { track, tag, .. } => (vec![*track], Some(*tag)),
        OperationKind::RemoveTagFromTrack { tag, tracks } => (tracks.clone(), Some(*tag)),
        OperationKind::RecordPlayIntent {
            source: PlaySource::Tag(tag),
        } => (Vec::new(), Some(*tag)),
        OperationKind::RecordPlayIntent { .. }
        | OperationKind::SetArtistField { .. }
        | OperationKind::Observed { .. }
        | OperationKind::RegisterTrack(_)
        | OperationKind::RegisterTag { .. }
        | OperationKind::AddDevice { .. }
        | OperationKind::DescribeDevice { .. }
        | OperationKind::RemoveDevice { .. }
        | OperationKind::InitializeDiscoverySecret { .. }
        | OperationKind::AcquiredFiles { .. }
        | OperationKind::ReleasedFiles { .. } => (Vec::new(), None),
    };
    if let [track] = tracks.as_slice() {
        let key = projection::track_key(*track);
        let mut rows = connection
            .query("SELECT 1 FROM tracks WHERE id = ?1", [key.as_str()])
            .await?;
        if rows.next().await?.is_none() {
            return Err(CatalogError::NotFound(format!("track {key}")));
        }
    } else if !tracks.is_empty() {
        let placeholders = vec!["?"; tracks.len()].join(", ");
        let keys: Vec<String> = tracks.iter().map(|t| projection::track_key(*t)).collect();
        let mut rows = connection
            .query(
                &format!("SELECT COUNT(*) FROM tracks WHERE id IN ({placeholders})"),
                params_from_iter(keys),
            )
            .await?;
        let found = rows
            .next()
            .await?
            .map_or(0, |row| row.get::<i64>(0).unwrap_or(0)) as usize;
        if found != tracks.len() {
            return Err(CatalogError::NotFound("track".to_owned()));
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

/// `blobs` as file-list operations made by `kind`: canonical lists (sorted,
/// without duplicates) of at most [`ops::MAX_FILES_PER_OPERATION`]. None for
/// no blobs.
fn file_lists(
    mut blobs: Vec<BlobId>,
    kind: impl Fn(Vec<BlobId>) -> OperationKind,
) -> Vec<OperationKind> {
    blobs.sort();
    blobs.dedup();
    (blobs.chunks(ops::MAX_FILES_PER_OPERATION))
        .map(|chunk| kind(chunk.to_vec()))
        .collect()
}

/// A cursor holding its pooled connection for the lifetime of the query.
pub struct TrackIdRows(crate::readers::ReadRows);
impl TrackIdRows {
    pub async fn next(&mut self) -> Result<Option<TrackId>, CatalogError> {
        self.0
            .next()
            .await?
            .map(|row| Ok(TrackId(row.get(0)?)))
            .transpose()
    }
}
fn position_error(error: ops::PositionError) -> CatalogError {
    CatalogError::InvalidInput(error.to_string())
}

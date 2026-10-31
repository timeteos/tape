use std::path::{Path, PathBuf};
use std::sync::Arc;

use libsql::{Builder, Connection, params, params_from_iter};
use tape_core::{
    Album, AlbumGroup, AlbumGroupQuery, AlbumId, AlbumQuery, Artist, ArtistId, ArtistQuery, BlobId,
    DeviceId, NodeId, OpId, Operation, OperationKind, Tag, TagId, TagQuery, Track, TrackFilter,
    TrackId, TrackQuery, TrackRegistration, TrackSort, VersionVector,
};
use tokio::sync::{Mutex, broadcast};

use crate::operation_log::{
    current_clock, insert_operation, next_sequence, operation_exists, tx_operation_exists,
};
use crate::projection::apply_projection;
use crate::read_models::{attach_track_tags, read_tracks};
use crate::types::{
    AddTag, AddTrack, ApplyOutcome, ApplySummary, BlobCacheEntry, BlobCacheStatus, BlobMetadata,
    CatalogConfig, CatalogTrackRow, KnownDevice, KnownPeer, LibraryInfo, LocalDeviceInfo, TagUsage,
};
use crate::util::{append_limit_offset, create_parent_dir, i64_to_u32, now_ms, option_id};
use crate::{CatalogError, CatalogFuture, CatalogService, query_sql, schema};

#[derive(Clone)]
pub struct Catalog {
    pub(crate) inner: Arc<CatalogInner>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DatabaseSnapshot {
    pub path: PathBuf,
    pub size_bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CatalogOperationEvent {
    pub operation: Operation,
}

pub(crate) struct CatalogInner {
    pub(crate) device_id: DeviceId,
    pub(crate) node_id: NodeId,
    pub(crate) connection: Connection,
    pub(crate) db_path: PathBuf,
    pub(crate) mutation_lock: Mutex<()>,
    operation_events: broadcast::Sender<CatalogOperationEvent>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CatalogOpenMode {
    Create,
    Existing,
}

impl Catalog {
    /// Open an existing catalog database without creating schema or rewriting
    /// database-owned identity rows.
    pub async fn open(config: CatalogConfig) -> Result<Self, CatalogError> {
        Self::open_with_mode(config, CatalogOpenMode::Existing).await
    }

    /// Initialize a new catalog database and write its initial library/device
    /// identity rows.
    pub async fn create(config: CatalogConfig) -> Result<Self, CatalogError> {
        Self::open_with_mode(config, CatalogOpenMode::Create).await
    }

    async fn open_with_mode(
        config: CatalogConfig,
        mode: CatalogOpenMode,
    ) -> Result<Self, CatalogError> {
        let db_existed = config.db_path.exists();
        if mode == CatalogOpenMode::Existing
            && !db_existed
            && config.db_path != Path::new(":memory:")
        {
            return Err(CatalogError::NotFound(format!(
                "catalog database does not exist: {}",
                config.db_path.display()
            )));
        }

        if mode == CatalogOpenMode::Create && !db_existed {
            eprintln!(
                "[tape-catalog] catalog database does not exist, creating {}",
                config.db_path.display()
            );
        }
        create_parent_dir(&config.db_path)?;
        let db_path = config.db_path.clone();
        let device_id = config.device_id;
        let node_id = config.node_id;
        let device_name = config.device_name;
        let library_name = config.library_name;
        let database = Builder::new_local(config.db_path).build().await?;
        let connection = database.connect()?;

        match mode {
            CatalogOpenMode::Create => schema::initialize(&connection).await?,
            CatalogOpenMode::Existing => schema::validate(&connection).await?,
        }

        if mode == CatalogOpenMode::Create && !db_existed {
            eprintln!(
                "[tape-catalog] catalog database created {}",
                db_path.display()
            );
        }
        if mode == CatalogOpenMode::Create {
            ensure_catalog_identity(
                &connection,
                &device_id,
                &node_id,
                &device_name,
                &library_name,
            )
            .await?;
        }
        let (operation_events, _) = broadcast::channel(256);

        Ok(Self {
            inner: Arc::new(CatalogInner {
                device_id,
                node_id,
                connection,
                db_path,
                mutation_lock: Mutex::new(()),
                operation_events,
            }),
        })
    }

    pub fn subscribe_operations(&self) -> broadcast::Receiver<CatalogOperationEvent> {
        self.inner.operation_events.subscribe()
    }

    pub fn device_id(&self) -> &DeviceId {
        &self.inner.device_id
    }

    pub fn node_id(&self) -> &NodeId {
        &self.inner.node_id
    }

    pub fn db_path(&self) -> &std::path::Path {
        &self.inner.db_path
    }

    pub async fn export_database_snapshot(
        &self,
        destination: &Path,
    ) -> Result<DatabaseSnapshot, CatalogError> {
        create_parent_dir(destination)?;

        let _guard = self.inner.mutation_lock.lock().await;
        let _ = std::fs::remove_file(destination);
        let mut checkpoint_rows = self
            .inner
            .connection
            .query("PRAGMA wal_checkpoint(TRUNCATE)", ())
            .await?;
        while checkpoint_rows.next().await?.is_some() {}
        std::fs::copy(&self.inner.db_path, destination).map_err(|error| {
            CatalogError::Database(format!(
                "failed to copy catalog database snapshot from {} to {}: {error}",
                self.inner.db_path.display(),
                destination.display()
            ))
        })?;
        let file = std::fs::OpenOptions::new()
            .read(true)
            .open(destination)
            .map_err(|error| {
                CatalogError::Database(format!(
                    "failed to open catalog database snapshot {} for sync: {error}",
                    destination.display()
                ))
            })?;
        file.sync_all().map_err(|error| {
            CatalogError::Database(format!(
                "failed to sync catalog database snapshot {}: {error}",
                destination.display()
            ))
        })?;
        let metadata = file.metadata().map_err(|error| {
            CatalogError::Database(format!(
                "failed to stat catalog database snapshot {}: {error}",
                destination.display()
            ))
        })?;
        eprintln!(
            "[tape-catalog] exported database snapshot source={} destination={} len={}",
            self.inner.db_path.display(),
            destination.display(),
            metadata.len()
        );
        Ok(DatabaseSnapshot {
            path: destination.to_owned(),
            size_bytes: metadata.len(),
        })
    }

    pub async fn database_size_bytes(&self) -> Result<u64, CatalogError> {
        let _guard = self.inner.mutation_lock.lock().await;
        let mut checkpoint_rows = self
            .inner
            .connection
            .query("PRAGMA wal_checkpoint(TRUNCATE)", ())
            .await?;
        while checkpoint_rows.next().await?.is_some() {}
        std::fs::metadata(&self.inner.db_path)
            .map(|metadata| metadata.len())
            .map_err(|error| {
                CatalogError::Database(format!(
                    "failed to stat catalog database {}: {error}",
                    self.inner.db_path.display()
                ))
            })
    }

    pub async fn library_info(&self) -> Result<LibraryInfo, CatalogError> {
        read_library_info(&self.inner.connection).await
    }

    pub async fn local_device_info(&self) -> Result<LocalDeviceInfo, CatalogError> {
        read_local_device_info(&self.inner.connection).await
    }

    pub async fn is_main_node(&self) -> Result<bool, CatalogError> {
        Ok(self.library_info().await?.main_node_id == self.inner.node_id)
    }

    pub async fn known_devices(&self) -> Result<Vec<KnownDevice>, CatalogError> {
        let mut rows = self
            .inner
            .connection
            .query(
                "SELECT device_id, node_id, display_name, added_at_ms, updated_at_ms FROM devices ORDER BY display_name COLLATE NOCASE ASC, node_id ASC",
                (),
            )
            .await?;

        let mut devices = Vec::new();
        while let Some(row) = rows.next().await? {
            devices.push(KnownDevice {
                device_id: DeviceId(row.get(0)?),
                node_id: NodeId(row.get(1)?),
                display_name: row.get(2)?,
                added_at_ms: row.get(3)?,
                updated_at_ms: row.get(4)?,
            });
        }
        Ok(devices)
    }

    pub async fn known_peer(&self, node_id: &NodeId) -> Result<Option<KnownPeer>, CatalogError> {
        let mut rows = self
            .inner
            .connection
            .query(
                "SELECT node_id, device_id, last_device_name, last_replication_address, last_pairing_address, last_seen_at_ms, last_reachable_at_ms, last_error FROM known_peers WHERE node_id = ?1 LIMIT 1",
                params![node_id.0.as_str()],
            )
            .await?;

        let Some(row) = rows.next().await? else {
            return Ok(None);
        };

        Ok(Some(KnownPeer {
            node_id: NodeId(row.get(0)?),
            device_id: DeviceId(row.get(1)?),
            last_device_name: row.get(2)?,
            last_replication_address: row.get(3)?,
            last_pairing_address: row.get(4)?,
            last_seen_at_ms: row.get(5)?,
            last_reachable_at_ms: row.get(6)?,
            last_error: row.get(7)?,
        }))
    }

    pub async fn known_peers(&self) -> Result<Vec<KnownPeer>, CatalogError> {
        let mut rows = self
            .inner
            .connection
            .query(
                "SELECT node_id, device_id, last_device_name, last_replication_address, last_pairing_address, last_seen_at_ms, last_reachable_at_ms, last_error FROM known_peers ORDER BY last_device_name COLLATE NOCASE ASC, node_id ASC",
                (),
            )
            .await?;

        let mut peers = Vec::new();
        while let Some(row) = rows.next().await? {
            peers.push(KnownPeer {
                node_id: NodeId(row.get(0)?),
                device_id: DeviceId(row.get(1)?),
                last_device_name: row.get(2)?,
                last_replication_address: row.get(3)?,
                last_pairing_address: row.get(4)?,
                last_seen_at_ms: row.get(5)?,
                last_reachable_at_ms: row.get(6)?,
                last_error: row.get(7)?,
            });
        }
        Ok(peers)
    }

    pub async fn upsert_known_peer(&self, peer: &KnownPeer) -> Result<(), CatalogError> {
        self.inner
            .connection
            .execute(
                r#"
                INSERT INTO known_peers (
                    node_id,
                    device_id,
                    last_device_name,
                    last_replication_address,
                    last_pairing_address,
                    last_seen_at_ms,
                    last_reachable_at_ms,
                    last_error
                )
                VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
                ON CONFLICT(node_id) DO UPDATE SET
                    device_id = excluded.device_id,
                    last_device_name = excluded.last_device_name,
                    last_replication_address = excluded.last_replication_address,
                    last_pairing_address = excluded.last_pairing_address,
                    last_seen_at_ms = excluded.last_seen_at_ms,
                    last_reachable_at_ms = excluded.last_reachable_at_ms,
                    last_error = excluded.last_error
                "#,
                params![
                    peer.node_id.0.as_str(),
                    peer.device_id.0.as_str(),
                    peer.last_device_name.as_str(),
                    peer.last_replication_address.as_deref(),
                    peer.last_pairing_address.as_deref(),
                    peer.last_seen_at_ms,
                    peer.last_reachable_at_ms,
                    peer.last_error.as_deref(),
                ],
            )
            .await?;
        Ok(())
    }

    pub async fn tracks(&self, query: TrackQuery) -> Result<Vec<Track>, CatalogError> {
        let query = query_sql::tracks_query(query)?;
        let mut rows = self
            .inner
            .connection
            .query(&query.sql, params_from_iter(query.params))
            .await?;
        let mut tracks = read_tracks(&mut rows).await?;
        attach_track_tags(&self.inner.connection, &mut tracks).await?;
        Ok(tracks)
    }

    pub async fn track_view_rows(
        &self,
        query: TrackQuery,
    ) -> Result<Vec<CatalogTrackRow>, CatalogError> {
        let query = query_sql::track_view_rows_query(query)?;
        let mut rows = self
            .inner
            .connection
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
                artwork_path: row.get::<Option<String>>(10)?.map(PathBuf::from),
                duration_seconds: row
                    .get::<Option<i64>>(11)?
                    .map(|value| i64_to_u32(value, "duration"))
                    .transpose()?,
                local_path: row.get::<Option<String>>(12)?.map(PathBuf::from),
                blob_status: row
                    .get::<Option<String>>(13)?
                    .map(blob_status_from_text)
                    .transpose()?,
            });
        }
        attach_track_row_tags(&self.inner.connection, &mut tracks).await?;
        Ok(tracks)
    }

    pub async fn count_tracks(&self, filter: TrackFilter) -> Result<usize, CatalogError> {
        let query = query_sql::track_count_query(filter)?;
        let mut rows = self
            .inner
            .connection
            .query(&query.sql, params_from_iter(query.params))
            .await?;
        let Some(row) = rows.next().await? else {
            return Ok(0);
        };
        let count: i64 = row.get(0)?;
        usize::try_from(count)
            .map_err(|_| CatalogError::Database(format!("invalid track count {count}")))
    }

    pub async fn list_tracks(&self) -> Result<Vec<Track>, CatalogError> {
        self.tracks(TrackQuery::new()).await
    }

    pub async fn missing_artwork_blob_ids(&self) -> Result<Vec<BlobId>, CatalogError> {
        Ok(self
            .missing_artwork_blobs()
            .await?
            .into_iter()
            .map(|blob| blob.blob_id)
            .collect())
    }

    pub async fn missing_artwork_blobs(&self) -> Result<Vec<BlobMetadata>, CatalogError> {
        let mut rows = self
            .inner
            .connection
            .query(
                r#"
                SELECT referenced_artwork.blob_id, blob_metadata.size_bytes
                FROM (
                    SELECT cover_art_blob_id AS blob_id
                    FROM tracks
                    WHERE cover_art_blob_id IS NOT NULL

                    UNION

                    SELECT cover_art_blob_id AS blob_id
                    FROM albums
                    WHERE cover_art_blob_id IS NOT NULL
                ) referenced_artwork
                LEFT JOIN blob_cache
                    ON blob_cache.blob_id = referenced_artwork.blob_id
                    AND blob_cache.status = 'present'
                    AND blob_cache.local_path IS NOT NULL
                LEFT JOIN blob_metadata
                    ON blob_metadata.blob_id = referenced_artwork.blob_id
                WHERE blob_cache.blob_id IS NULL
                ORDER BY referenced_artwork.blob_id ASC
                "#,
                params![],
            )
            .await?;

        let mut blobs = Vec::new();
        while let Some(row) = rows.next().await? {
            let blob_id = BlobId(row.get::<String>(0)?);
            let size_bytes = row.get::<Option<i64>>(1)?.ok_or_else(|| {
                CatalogError::Database(format!(
                    "missing replicated size metadata for blob {}",
                    blob_id.0
                ))
            })?;
            blobs.push(BlobMetadata {
                blob_id,
                size_bytes: u64::try_from(size_bytes).map_err(|_| {
                    CatalogError::Database("blob size metadata is negative".to_owned())
                })?,
            });
        }
        Ok(blobs)
    }

    pub async fn blob_metadata(
        &self,
        blob_id: &BlobId,
    ) -> Result<Option<BlobMetadata>, CatalogError> {
        let mut rows = self
            .inner
            .connection
            .query(
                "SELECT size_bytes FROM blob_metadata WHERE blob_id = ?1 LIMIT 1",
                params![blob_id.0.as_str()],
            )
            .await?;
        let Some(row) = rows.next().await? else {
            return Ok(None);
        };
        let size_bytes: i64 = row.get(0)?;
        Ok(Some(BlobMetadata {
            blob_id: blob_id.clone(),
            size_bytes: u64::try_from(size_bytes)
                .map_err(|_| CatalogError::Database("blob size metadata is negative".to_owned()))?,
        }))
    }

    pub async fn search_tracks(&self, query: &str) -> Result<Vec<Track>, CatalogError> {
        let filter = if query.trim().is_empty() {
            TrackFilter::All
        } else {
            TrackFilter::text(query)
        };
        self.tracks(TrackQuery::new().filter(filter)).await
    }

    pub async fn track(&self, id: &TrackId) -> Result<Option<Track>, CatalogError> {
        Ok(self
            .tracks(
                TrackQuery::new()
                    .filter(tape_core::TrackFilter::id(id.clone()))
                    .limit(1),
            )
            .await?
            .into_iter()
            .next())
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
                year: row.get(3)?,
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
                year: row.get(4)?,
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
        let mut sql =
            String::from("SELECT id, name, sort_name FROM artists ORDER BY sort_name ASC, id ASC");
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
        let mut sql = String::from(
            "SELECT id, name FROM tags ORDER BY last_used DESC, name COLLATE NOCASE ASC, id ASC",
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
            tags.push(Tag {
                id: TagId(row.get(0)?),
                name: row.get(1)?,
            });
        }
        Ok(tags)
    }

    pub async fn list_tags(&self) -> Result<Vec<Tag>, CatalogError> {
        self.tags(TagQuery::new()).await
    }

    pub async fn tag_usage(&self, query: TagQuery) -> Result<Vec<TagUsage>, CatalogError> {
        let mut sql = String::from(
            r#"
            SELECT tags.id, tags.name, tags.last_used, COUNT(track_tags.track_id) AS track_count
            FROM tags
            LEFT JOIN track_tags ON track_tags.tag_id = tags.id
            GROUP BY tags.id, tags.name, tags.last_used
            ORDER BY tags.last_used DESC, tags.name COLLATE NOCASE ASC, tags.id ASC
            "#,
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
                },
                last_used: row.get::<i64>(2)? as u64,
                track_count: i64_to_u32(row.get(3)?, "track_count")?,
            });
        }
        Ok(tags)
    }

    pub async fn tag(&self, id: &TagId) -> Result<Option<Tag>, CatalogError> {
        Ok(self
            .tags(TagQuery::new())
            .await?
            .into_iter()
            .find(|tag| tag.id == *id))
    }

    pub async fn add_track(&self, input: AddTrack) -> Result<TrackId, CatalogError> {
        let id = input.track_id.clone();
        self.apply_local(OperationKind::RegisterTrack {
            track: input.into(),
        })
        .await?;
        Ok(id)
    }

    pub async fn register_track(
        &self,
        track: TrackRegistration,
    ) -> Result<ApplyOutcome, CatalogError> {
        self.apply_local(OperationKind::RegisterTrack { track })
            .await
    }

    pub async fn register_tracks(
        &self,
        tracks: Vec<TrackRegistration>,
    ) -> Result<ApplySummary, CatalogError> {
        self.apply_local_batch(
            tracks
                .into_iter()
                .map(|track| OperationKind::RegisterTrack { track })
                .collect(),
        )
        .await
    }

    pub async fn add_tag(&self, input: AddTag) -> Result<TagId, CatalogError> {
        let id = input.tag_id.clone();
        self.apply_local(OperationKind::RegisterTag {
            tag: Tag {
                id: input.tag_id,
                name: input.name,
            },
        })
        .await?;
        Ok(id)
    }

    pub async fn register_tag(
        &self,
        tag_id: impl Into<TagId>,
        name: impl Into<String>,
    ) -> Result<ApplyOutcome, CatalogError> {
        self.apply_local(OperationKind::RegisterTag {
            tag: Tag {
                id: tag_id.into(),
                name: name.into(),
            },
        })
        .await
    }

    pub async fn add_tag_to_track(
        &self,
        track_id: impl Into<TrackId>,
        tag_id: impl Into<TagId>,
    ) -> Result<ApplyOutcome, CatalogError> {
        self.apply_local(OperationKind::AddTagToTrack {
            track_id: track_id.into(),
            tag_id: tag_id.into(),
        })
        .await
    }

    pub async fn add_tag_to_tracks(
        &self,
        track_ids: Vec<TrackId>,
        tag_id: impl Into<TagId>,
    ) -> Result<ApplySummary, CatalogError> {
        let tag_id = tag_id.into();
        self.apply_local_batch(
            track_ids
                .into_iter()
                .map(|track_id| OperationKind::AddTagToTrack {
                    track_id,
                    tag_id: tag_id.clone(),
                })
                .collect(),
        )
        .await
    }

    pub async fn remove_tag_from_track(
        &self,
        track_id: impl Into<TrackId>,
        tag_id: impl Into<TagId>,
    ) -> Result<ApplyOutcome, CatalogError> {
        let track_id = track_id.into();
        let tag_id = tag_id.into();
        let removed_adds = self.observed_tag_adds(&track_id, &tag_id).await?;
        self.apply_local(OperationKind::RemoveTagFromTrack {
            track_id,
            tag_id,
            removed_adds,
        })
        .await
    }

    pub async fn delete_tag(&self, tag_id: impl Into<TagId>) -> Result<ApplyOutcome, CatalogError> {
        self.apply_local(OperationKind::DeleteTag {
            tag_id: tag_id.into(),
        })
        .await
    }

    pub async fn rename_tag(
        &self,
        tag_id: impl Into<TagId>,
        new_name: impl Into<String>,
    ) -> Result<ApplyOutcome, CatalogError> {
        self.apply_local(OperationKind::RenameTag {
            tag_id: tag_id.into(),
            new_name: new_name.into(),
        })
        .await
    }

    pub async fn record_listen(
        &self,
        track_id: impl Into<TrackId>,
        count: u64,
    ) -> Result<ApplyOutcome, CatalogError> {
        self.apply_local(OperationKind::RecordListen {
            track_id: track_id.into(),
            count,
        })
        .await
    }

    pub async fn record_listening_time(
        &self,
        track_id: impl Into<TrackId>,
        seconds: u64,
    ) -> Result<ApplyOutcome, CatalogError> {
        self.apply_local(OperationKind::RecordListeningTime {
            track_id: track_id.into(),
            seconds,
        })
        .await
    }

    pub async fn set_cover_art(
        &self,
        track_id: impl Into<TrackId>,
        blob_id: impl Into<tape_core::BlobId>,
        size_bytes: u64,
    ) -> Result<ApplyOutcome, CatalogError> {
        self.apply_local(OperationKind::SetCoverArt {
            track_id: track_id.into(),
            blob_id: blob_id.into(),
            size_bytes,
        })
        .await
    }

    pub async fn set_cover_arts(
        &self,
        entries: Vec<(TrackId, BlobId, u64)>,
    ) -> Result<ApplySummary, CatalogError> {
        self.apply_local_batch(
            entries
                .into_iter()
                .map(
                    |(track_id, blob_id, size_bytes)| OperationKind::SetCoverArt {
                        track_id,
                        blob_id,
                        size_bytes,
                    },
                )
                .collect(),
        )
        .await
    }

    pub async fn tracks_with_tag(&self, tag_id: &TagId) -> Result<Vec<Track>, CatalogError> {
        self.tracks(
            TrackQuery::new()
                .filter(TrackFilter::has_tag(tag_id.clone()))
                .sort([TrackSort::Artist, TrackSort::Album, TrackSort::TrackNumber]),
        )
        .await
    }

    pub async fn local_operations(&self) -> Result<Vec<Operation>, CatalogError> {
        Ok(self
            .all_operations()
            .await?
            .into_iter()
            .filter(|operation| operation.id.device_id == self.inner.device_id)
            .collect())
    }

    pub async fn all_operations(&self) -> Result<Vec<Operation>, CatalogError> {
        let mut rows = self
            .inner
            .connection
            .query(
                "SELECT payload FROM operations ORDER BY device_id ASC, sequence ASC",
                (),
            )
            .await?;
        let mut operations = Vec::new();
        while let Some(row) = rows.next().await? {
            let payload: String = row.get(0)?;
            operations.push(serde_json::from_str(&payload)?);
        }
        Ok(operations)
    }

    pub async fn current_clock(&self) -> Result<VersionVector, CatalogError> {
        current_clock(&self.inner.connection).await
    }

    pub async fn contains_operation(&self, op_id: &OpId) -> Result<bool, CatalogError> {
        operation_exists(&self.inner.connection, op_id).await
    }

    pub async fn apply_remote_operation(
        &self,
        operation: Operation,
    ) -> Result<ApplyOutcome, CatalogError> {
        let summary = self.apply_remote_operations(vec![operation]).await?;
        if summary.duplicates == 1 {
            Ok(ApplyOutcome::Duplicate)
        } else {
            Ok(ApplyOutcome::Applied)
        }
    }

    pub async fn apply(&self, operation: Operation) -> Result<ApplyOutcome, CatalogError> {
        self.apply_remote_operation(operation).await
    }

    pub async fn apply_remote_operations(
        &self,
        operations: Vec<Operation>,
    ) -> Result<ApplySummary, CatalogError> {
        let _guard = self.inner.mutation_lock.lock().await;
        let tx = self.inner.connection.transaction().await?;
        let mut summary = ApplySummary::default();
        for operation in operations {
            operation.validate().map_err(CatalogError::Core)?;
            if tx_operation_exists(&tx, &operation).await? {
                summary.duplicates += 1;
                continue;
            }
            insert_operation(&tx, &operation, now_ms()?).await?;
            apply_projection(&tx, &operation, now_ms()?).await?;
            summary.applied += 1;
        }
        tx.commit().await?;
        Ok(summary)
    }

    async fn apply_local(&self, kind: OperationKind) -> Result<ApplyOutcome, CatalogError> {
        let _guard = self.inner.mutation_lock.lock().await;
        let operation = self.next_operation(kind).await?;
        let tx = self.inner.connection.transaction().await?;
        if tx_operation_exists(&tx, &operation).await? {
            tx.rollback().await?;
            return Ok(ApplyOutcome::Duplicate);
        }
        insert_operation(&tx, &operation, now_ms()?).await?;
        apply_projection(&tx, &operation, now_ms()?).await?;
        tx.commit().await?;
        let _ = self.inner.operation_events.send(CatalogOperationEvent {
            operation: operation.clone(),
        });
        Ok(ApplyOutcome::Applied)
    }

    async fn apply_local_batch(
        &self,
        kinds: Vec<OperationKind>,
    ) -> Result<ApplySummary, CatalogError> {
        if kinds.is_empty() {
            return Ok(ApplySummary::default());
        }

        eprintln!("[tape-catalog] applying {} local operations", kinds.len());
        let _guard = self.inner.mutation_lock.lock().await;
        let tx = self.inner.connection.transaction().await?;
        let mut sequence = next_sequence(&self.inner.connection, &self.inner.device_id).await?;
        let mut basis = current_clock(&self.inner.connection).await?;
        let mut summary = ApplySummary::default();
        let mut operations = Vec::new();

        for kind in kinds {
            let operation = Operation {
                id: OpId::new(self.inner.device_id.clone(), sequence),
                basis: basis.clone(),
                kind,
            };
            sequence += 1;
            basis.observe(&operation.id);

            if tx_operation_exists(&tx, &operation).await? {
                summary.duplicates += 1;
                continue;
            }

            operation.validate().map_err(CatalogError::Core)?;
            let timestamp_ms = now_ms()?;
            insert_operation(&tx, &operation, timestamp_ms).await?;
            apply_projection(&tx, &operation, timestamp_ms).await?;
            operations.push(operation);
            summary.applied += 1;
        }

        tx.commit().await?;

        for operation in operations {
            let _ = self
                .inner
                .operation_events
                .send(CatalogOperationEvent { operation });
        }

        eprintln!(
            "[tape-catalog] local operation batch committed applied={} duplicates={}",
            summary.applied, summary.duplicates
        );
        Ok(summary)
    }

    async fn next_operation(&self, kind: OperationKind) -> Result<Operation, CatalogError> {
        let sequence = next_sequence(&self.inner.connection, &self.inner.device_id).await?;
        let basis = current_clock(&self.inner.connection).await?;
        Ok(Operation {
            id: OpId::new(self.inner.device_id.clone(), sequence),
            basis,
            kind,
        })
    }

    async fn observed_tag_adds(
        &self,
        track_id: &TrackId,
        tag_id: &TagId,
    ) -> Result<std::collections::BTreeSet<OpId>, CatalogError> {
        let mut live_adds = std::collections::BTreeSet::new();
        for operation in self.all_operations().await? {
            match operation.kind {
                OperationKind::AddTagToTrack {
                    track_id: op_track_id,
                    tag_id: op_tag_id,
                } if op_track_id == *track_id && op_tag_id == *tag_id => {
                    live_adds.insert(operation.id);
                }
                OperationKind::RemoveTagFromTrack {
                    track_id: op_track_id,
                    tag_id: op_tag_id,
                    removed_adds,
                } if op_track_id == *track_id && op_tag_id == *tag_id => {
                    for removed_add in removed_adds {
                        live_adds.remove(&removed_add);
                    }
                }
                _ => {}
            }
        }
        Ok(live_adds)
    }

    /// Copies all projection tables (artists, albums, tags, tracks, track_tags)
    /// from a source database file into this catalog. This is used for initial
    /// device setup: the source device sends its .db file, and the new device
    /// ingests it into its (empty) catalog.
    ///
    /// No operations are created — this only populates the projection tables.
    pub async fn ingest_database(&self, source_path: &std::path::Path) -> Result<(), CatalogError> {
        let metadata = tokio::fs::metadata(source_path).await.map_err(|error| {
            CatalogError::Database(format!(
                "failed to stat incoming database {}: {error}",
                source_path.display()
            ))
        })?;
        eprintln!(
            "[tape-catalog] ingest_database source={} len={} readonly={}",
            source_path.display(),
            metadata.len(),
            metadata.permissions().readonly()
        );

        let copy_result: Result<(), CatalogError> = async {
            let _guard = self.inner.mutation_lock.lock().await;
            let source_sql = sql_string_literal(source_path);
            // Android/libsql returned "disk I/O error" when ingest opened the
            // downloaded database through a second libsql connection and copied
            // rows through Rust into the local catalog transaction. Keep the
            // whole import inside the destination SQLite connection instead:
            // attach the incoming snapshot and copy with INSERT ... SELECT.
            // This also makes failures table-specific and avoids relying on
            // cross-connection file access behavior on Android app storage.
            self.inner
                .connection
                .execute(&format!("ATTACH DATABASE {source_sql} AS incoming_catalog"), ())
                .await
                .map_err(|error| {
                    CatalogError::Database(format!(
                        "attach incoming database {} failed: {error}",
                        source_path.display()
                    ))
                })?;

            let tx = self.inner.connection.transaction().await?;
            let now = now_ms()?;

            tx.execute(
                r#"
                INSERT OR REPLACE INTO library_info (
                    id, library_id, library_name, main_node_id, created_at_ms, updated_at_ms
                )
                SELECT 1, library_id, library_name, main_node_id, created_at_ms, updated_at_ms
                FROM incoming_catalog.library_info
                WHERE id = 1
                "#,
                (),
            )
            .await
            .map_err(|error| CatalogError::Database(format!("copy library_info failed: {error}")))?;

            tx.execute(
                r#"
                INSERT OR REPLACE INTO devices (
                    device_id, node_id, display_name, added_at_ms, updated_at_ms
                )
                SELECT device_id, node_id, display_name, added_at_ms, updated_at_ms
                FROM incoming_catalog.devices
                "#,
                (),
            )
            .await
            .map_err(|error| CatalogError::Database(format!("copy devices failed: {error}")))?;

            tx.execute(
                r#"
                INSERT OR REPLACE INTO devices (device_id, node_id, display_name, added_at_ms, updated_at_ms)
                SELECT device_id, node_id, device_name, ?1, ?1 FROM incoming_catalog.local_device WHERE id = 1
                "#,
                params![now],
            )
            .await
            .map_err(|error| {
                CatalogError::Database(format!("copy source local_device into devices failed: {error}"))
            })?;

            tx.execute(
                r#"
                INSERT OR REPLACE INTO artists (id, name, sort_name, created_at_ms, updated_at_ms)
                SELECT id, name, sort_name, ?1, ?1 FROM incoming_catalog.artists
                "#,
                params![now],
            )
            .await
            .map_err(|error| CatalogError::Database(format!("copy artists failed: {error}")))?;

            tx.execute(
                r#"
                INSERT OR REPLACE INTO albums (
                    id, title, artist_id, year, cover_art_blob_id, created_at_ms, updated_at_ms
                )
                SELECT id, title, artist_id, year, cover_art_blob_id, ?1, ?1
                FROM incoming_catalog.albums
                "#,
                params![now],
            )
            .await
            .map_err(|error| CatalogError::Database(format!("copy albums failed: {error}")))?;

            tx.execute(
                r#"
                INSERT OR REPLACE INTO tags (
                    id, name, sort_by, last_used, created_at_ms, updated_at_ms
                )
                SELECT id, name, sort_by, last_used, ?1, ?1 FROM incoming_catalog.tags
                "#,
                params![now],
            )
            .await
            .map_err(|error| CatalogError::Database(format!("copy tags failed: {error}")))?;

            tx.execute(
                r#"
                INSERT OR REPLACE INTO tracks (
                    id, blob_id, file_path, title, artist_id, artist_name, album_id,
                    album_title, track_number, disc_number, duration_seconds, release_year,
                    cover_art_blob_id, source_kind, source_payload, listen_count,
                    listening_seconds, created_at_ms, updated_at_ms
                )
                SELECT
                    id, blob_id, file_path, title, artist_id, artist_name, album_id,
                    album_title, track_number, disc_number, duration_seconds, release_year,
                    cover_art_blob_id, source_kind, source_payload, listen_count,
                    listening_seconds, ?1, ?1
                FROM incoming_catalog.tracks
                "#,
                params![now],
            )
            .await
            .map_err(|error| CatalogError::Database(format!("copy tracks failed: {error}")))?;

            tx.execute(
                r#"
                INSERT OR REPLACE INTO blob_metadata (blob_id, size_bytes)
                SELECT blob_id, size_bytes FROM incoming_catalog.blob_metadata
                "#,
                (),
            )
            .await
            .map_err(|error| {
                CatalogError::Database(format!("copy blob metadata failed: {error}"))
            })?;

            tx.execute(
                r#"
                INSERT OR IGNORE INTO track_tags (track_id, tag_id, created_at_ms)
                SELECT track_id, tag_id, ?1 FROM incoming_catalog.track_tags
                "#,
                params![now],
            )
            .await
            .map_err(|error| CatalogError::Database(format!("copy track_tags failed: {error}")))?;

            tx.commit().await?;
            self.inner
                .connection
                .execute("DETACH DATABASE incoming_catalog", ())
                .await
                .map_err(|error| {
                    CatalogError::Database(format!("detach incoming database failed: {error}"))
                })?;
            Ok(())
        }
        .await;

        if copy_result.is_err() {
            let _ = self
                .inner
                .connection
                .execute("DETACH DATABASE incoming_catalog", ())
                .await;
        }

        copy_result.map_err(|error| {
            CatalogError::Database(format!(
                "failed while copying incoming database rows from {} into {}: {error}",
                source_path.display(),
                self.inner.db_path.display()
            ))
        })
    }
}

impl CatalogService for Catalog {
    fn node_id(&self) -> &NodeId {
        Catalog::node_id(self)
    }

    fn library_info<'a>(&'a self) -> CatalogFuture<'a, Result<LibraryInfo, CatalogError>> {
        Box::pin(async move { Catalog::library_info(self).await })
    }

    fn known_peer<'a>(
        &'a self,
        node_id: &'a NodeId,
    ) -> CatalogFuture<'a, Result<Option<KnownPeer>, CatalogError>> {
        Box::pin(async move { Catalog::known_peer(self, node_id).await })
    }

    fn known_peers<'a>(&'a self) -> CatalogFuture<'a, Result<Vec<KnownPeer>, CatalogError>> {
        Box::pin(async move { Catalog::known_peers(self).await })
    }

    fn upsert_known_peer<'a>(
        &'a self,
        peer: &'a KnownPeer,
    ) -> CatalogFuture<'a, Result<(), CatalogError>> {
        Box::pin(async move { Catalog::upsert_known_peer(self, peer).await })
    }

    fn tracks<'a>(
        &'a self,
        query: TrackQuery,
    ) -> CatalogFuture<'a, Result<Vec<Track>, CatalogError>> {
        Box::pin(async move { Catalog::tracks(self, query).await })
    }

    fn count_tracks<'a>(
        &'a self,
        filter: TrackFilter,
    ) -> CatalogFuture<'a, Result<usize, CatalogError>> {
        Box::pin(async move { Catalog::count_tracks(self, filter).await })
    }

    fn list_tracks<'a>(&'a self) -> CatalogFuture<'a, Result<Vec<Track>, CatalogError>> {
        Box::pin(async move { Catalog::list_tracks(self).await })
    }

    fn track<'a>(
        &'a self,
        id: &'a TrackId,
    ) -> CatalogFuture<'a, Result<Option<Track>, CatalogError>> {
        Box::pin(async move { Catalog::track(self, id).await })
    }

    fn tag<'a>(&'a self, id: &'a TagId) -> CatalogFuture<'a, Result<Option<Tag>, CatalogError>> {
        Box::pin(async move { Catalog::tag(self, id).await })
    }

    fn tag_usage<'a>(
        &'a self,
        query: TagQuery,
    ) -> CatalogFuture<'a, Result<Vec<TagUsage>, CatalogError>> {
        Box::pin(async move { Catalog::tag_usage(self, query).await })
    }

    fn add_tag<'a>(&'a self, input: AddTag) -> CatalogFuture<'a, Result<TagId, CatalogError>> {
        Box::pin(async move { Catalog::add_tag(self, input).await })
    }

    fn add_tag_to_track<'a>(
        &'a self,
        track_id: TrackId,
        tag_id: TagId,
    ) -> CatalogFuture<'a, Result<ApplyOutcome, CatalogError>> {
        Box::pin(async move { Catalog::add_tag_to_track(self, track_id, tag_id).await })
    }

    fn add_tag_to_tracks<'a>(
        &'a self,
        track_ids: Vec<TrackId>,
        tag_id: TagId,
    ) -> CatalogFuture<'a, Result<ApplySummary, CatalogError>> {
        Box::pin(async move { Catalog::add_tag_to_tracks(self, track_ids, tag_id).await })
    }

    fn remove_tag_from_track<'a>(
        &'a self,
        track_id: TrackId,
        tag_id: TagId,
    ) -> CatalogFuture<'a, Result<ApplyOutcome, CatalogError>> {
        Box::pin(async move { Catalog::remove_tag_from_track(self, track_id, tag_id).await })
    }

    fn rename_tag<'a>(
        &'a self,
        tag_id: TagId,
        new_name: String,
    ) -> CatalogFuture<'a, Result<ApplyOutcome, CatalogError>> {
        Box::pin(async move { Catalog::rename_tag(self, tag_id, new_name).await })
    }

    fn delete_tag<'a>(
        &'a self,
        tag_id: TagId,
    ) -> CatalogFuture<'a, Result<ApplyOutcome, CatalogError>> {
        Box::pin(async move { Catalog::delete_tag(self, tag_id).await })
    }

    fn blob_entry<'a>(
        &'a self,
        blob_id: &'a BlobId,
    ) -> CatalogFuture<'a, Result<Option<BlobCacheEntry>, CatalogError>> {
        Box::pin(async move { Catalog::blob_entry(self, blob_id).await })
    }

    fn upsert_blob_entry<'a>(
        &'a self,
        entry: BlobCacheEntry,
    ) -> CatalogFuture<'a, Result<(), CatalogError>> {
        Box::pin(async move { Catalog::upsert_blob_entry(self, entry).await })
    }

    fn reset_downloading_blobs_to_missing<'a>(
        &'a self,
    ) -> CatalogFuture<'a, Result<u64, CatalogError>> {
        Box::pin(async move { Catalog::reset_downloading_blobs_to_missing(self).await })
    }

    fn local_storage_bytes<'a>(&'a self) -> CatalogFuture<'a, Result<u64, CatalogError>> {
        Box::pin(async move { Catalog::local_storage_bytes(self).await })
    }

    fn ingest_database<'a>(
        &'a self,
        source_path: &'a Path,
    ) -> CatalogFuture<'a, Result<(), CatalogError>> {
        Box::pin(async move { Catalog::ingest_database(self, source_path).await })
    }
}

fn sql_string_literal(path: &std::path::Path) -> String {
    let escaped = path.to_string_lossy().replace('\'', "''");
    format!("'{escaped}'")
}

async fn ensure_catalog_identity(
    connection: &Connection,
    device_id: &DeviceId,
    node_id: &NodeId,
    device_name: &str,
    library_name: &str,
) -> Result<(), CatalogError> {
    let now = now_ms()?;
    let library_id = format!("library:{}:{now}", node_id.0);

    connection
        .execute(
            r#"
            INSERT OR IGNORE INTO library_info (
                id,
                library_id,
                library_name,
                main_node_id,
                created_at_ms,
                updated_at_ms
            )
            VALUES (1, ?1, ?2, ?3, ?4, ?4)
            "#,
            params![library_id, library_name, node_id.0.as_str(), now],
        )
        .await?;

    let existing_created_at = read_local_device_info(connection)
        .await
        .ok()
        .map(|device| device.created_at_ms)
        .unwrap_or(now);

    connection
        .execute(
            r#"
            INSERT INTO local_device (
                id,
                device_id,
                node_id,
                device_name,
                created_at_ms,
                updated_at_ms
            )
            VALUES (1, ?1, ?2, ?3, ?4, ?5)
            ON CONFLICT(id) DO UPDATE SET
                device_id = excluded.device_id,
                node_id = excluded.node_id,
                device_name = excluded.device_name,
                updated_at_ms = excluded.updated_at_ms
            "#,
            params![
                device_id.0.as_str(),
                node_id.0.as_str(),
                device_name,
                existing_created_at,
                now,
            ],
        )
        .await?;

    connection
        .execute(
            r#"
            INSERT INTO devices (device_id, node_id, display_name, added_at_ms, updated_at_ms)
            VALUES (?1, ?2, ?3, ?4, ?5)
            ON CONFLICT(device_id) DO UPDATE SET
                node_id = excluded.node_id,
                display_name = excluded.display_name,
                updated_at_ms = excluded.updated_at_ms
            "#,
            params![
                device_id.0.as_str(),
                node_id.0.as_str(),
                device_name,
                existing_created_at,
                now,
            ],
        )
        .await?;

    Ok(())
}

async fn read_library_info(connection: &Connection) -> Result<LibraryInfo, CatalogError> {
    let mut rows = connection
        .query(
            "SELECT library_id, library_name, main_node_id, created_at_ms, updated_at_ms FROM library_info WHERE id = 1 LIMIT 1",
            (),
        )
        .await?;

    let Some(row) = rows.next().await? else {
        return Err(CatalogError::Database(
            "catalog is missing library_info row".to_owned(),
        ));
    };

    Ok(LibraryInfo {
        library_id: row.get(0)?,
        library_name: row.get(1)?,
        main_node_id: NodeId(row.get(2)?),
        created_at_ms: row.get(3)?,
        updated_at_ms: row.get(4)?,
    })
}

async fn read_local_device_info(connection: &Connection) -> Result<LocalDeviceInfo, CatalogError> {
    let mut rows = connection
        .query(
            "SELECT device_id, node_id, device_name, created_at_ms, updated_at_ms FROM local_device WHERE id = 1 LIMIT 1",
            (),
        )
        .await?;

    let Some(row) = rows.next().await? else {
        return Err(CatalogError::Database(
            "catalog is missing local_device row".to_owned(),
        ));
    };

    Ok(LocalDeviceInfo {
        device_id: DeviceId(row.get(0)?),
        node_id: NodeId(row.get(1)?),
        device_name: row.get(2)?,
        created_at_ms: row.get(3)?,
        updated_at_ms: row.get(4)?,
    })
}

async fn attach_track_row_tags(
    connection: &Connection,
    tracks: &mut [CatalogTrackRow],
) -> Result<(), CatalogError> {
    if tracks.is_empty() {
        return Ok(());
    }

    let mut sql = String::from("SELECT track_id, tag_id FROM track_tags WHERE track_id IN (");
    let mut params = Vec::new();
    for (index, track) in tracks.iter().enumerate() {
        if index > 0 {
            sql.push_str(", ");
        }
        sql.push('?');
        params.push(libsql::Value::Text(track.track_id.0.clone()));
    }
    sql.push_str(") ORDER BY tag_id ASC");

    let mut rows = connection.query(&sql, params_from_iter(params)).await?;
    while let Some(row) = rows.next().await? {
        let track_id = TrackId(row.get(0)?);
        let tag_id = TagId(row.get(1)?);
        if let Some(track) = tracks.iter_mut().find(|track| track.track_id == track_id) {
            track.tag_ids.push(tag_id);
        }
    }

    Ok(())
}

fn blob_status_from_text(value: String) -> Result<BlobCacheStatus, CatalogError> {
    match value.as_str() {
        "missing" => Ok(BlobCacheStatus::Missing),
        "downloading" => Ok(BlobCacheStatus::Downloading),
        "present" => Ok(BlobCacheStatus::Present),
        other => Err(CatalogError::Database(format!(
            "unknown blob cache status {other}"
        ))),
    }
}

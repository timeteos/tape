use tokio::sync::Mutex;

use tape_core::{
    ApplyResult, BlobId, CatalogError as CoreCatalogError, CatalogSnapshot, DeviceId, OpId,
    Operation, OperationKind, Tag, TagId, Track, TrackId, TrackRegistration, TrackSource,
};
use tape_store::{
    BlobStore, CatalogStore, PersistOutcome, StoreError,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CatalogError {
    Core(CoreCatalogError),
    Store(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApplyOutcome {
    Applied,
    Duplicate,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrackPlaybackView {
    pub track: Track,
    pub playable_locally: bool,
}

pub struct CatalogEngine<Store> {
    device_id: DeviceId,
    store: Store,
    mutation_lock: Mutex<()>,
}

impl<Store> CatalogEngine<Store>
where
    Store: CatalogStore,
{
    pub fn new(device_id: impl Into<DeviceId>, store: Store) -> Self {
        Self {
            device_id: device_id.into(),
            store,
            mutation_lock: Mutex::new(()),
        }
    }

    pub fn device_id(&self) -> &DeviceId {
        &self.device_id
    }

    pub fn store(&self) -> &Store {
        &self.store
    }

    pub async fn apply(&self, operation: Operation) -> Result<ApplyOutcome, CatalogError> {
        let _guard = self.mutation_lock.lock().await;
        self.apply_locked(operation).await
    }

    pub async fn snapshot(&self) -> Result<CatalogSnapshot, CatalogError> {
        Ok(self.read_state().await?.snapshot())
    }

    pub async fn list_tracks(&self) -> Result<Vec<Track>, CatalogError> {
        Ok(self.snapshot().await?.tracks)
    }

    pub async fn list_tags(&self) -> Result<Vec<Tag>, CatalogError> {
        Ok(self.snapshot().await?.tags)
    }

    pub async fn track(&self, track_id: &TrackId) -> Result<Option<Track>, CatalogError> {
        Ok(self
            .snapshot()
            .await?
            .tracks
            .into_iter()
            .find(|track| &track.id == track_id))
    }

    pub async fn tag(&self, tag_id: &TagId) -> Result<Option<Tag>, CatalogError> {
        Ok(self
            .snapshot()
            .await?
            .tags
            .into_iter()
            .find(|tag| &tag.id == tag_id))
    }

    pub async fn search_tracks(&self, query: &str) -> Result<Vec<Track>, CatalogError> {
        let snapshot = self.snapshot().await?;
        let query = query.trim().to_lowercase();

        if query.is_empty() {
            return Ok(snapshot.tracks);
        }

        let tag_names_by_id = snapshot
            .tags
            .iter()
            .map(|tag| (tag.id.clone(), tag.name.to_lowercase()))
            .collect::<std::collections::BTreeMap<_, _>>();

        let mut tracks = snapshot.tracks;
        tracks.retain(|track| {
            track.title.to_lowercase().contains(&query)
                || track.artist_name.to_lowercase().contains(&query)
                || track
                    .album_title
                    .as_ref()
                    .is_some_and(|album_title| album_title.to_lowercase().contains(&query))
                || track.id.0.to_lowercase().contains(&query)
                || track.blob_id.0.to_lowercase().contains(&query)
                || track
                    .tags
                    .iter()
                    .filter_map(|tag_id| tag_names_by_id.get(tag_id))
                    .any(|tag_name| tag_name.contains(&query))
        });

        Ok(tracks)
    }

    pub async fn tracks_with_tag(&self, tag_id: &TagId) -> Result<Vec<Track>, CatalogError> {
        Ok(self
            .snapshot()
            .await?
            .tracks
            .into_iter()
            .filter(|track| track.tags.iter().any(|candidate| candidate == tag_id))
            .collect())
    }

    pub async fn local_operations(&self) -> Result<Vec<Operation>, CatalogError> {
        Ok(self
            .store
            .all_operations()
            .await
            .map_err(store_error_to_catalog_error)?
            .into_iter()
            .filter(|operation| operation.id.device_id == self.device_id)
            .collect())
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

    pub async fn register_track(
        &self,
        track: TrackRegistration,
    ) -> Result<ApplyOutcome, CatalogError> {
        self.apply_local(OperationKind::RegisterTrack { track }).await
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

    pub async fn remove_tag_from_track(
        &self,
        track_id: impl Into<TrackId>,
        tag_id: impl Into<TagId>,
    ) -> Result<ApplyOutcome, CatalogError> {
        let _guard = self.mutation_lock.lock().await;
        let state = self.read_state().await?;
        let track_id = track_id.into();
        let tag_id = tag_id.into();
        let removed_adds = state
            .observed_tag_adds(&track_id, &tag_id)
            .map_err(CatalogError::Core)?;

        self.apply_locked(local_operation(
            &self.device_id,
            &state,
            OperationKind::RemoveTagFromTrack {
                track_id,
                tag_id,
                removed_adds,
            },
        ))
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
        blob_id: impl Into<BlobId>,
    ) -> Result<ApplyOutcome, CatalogError> {
        self.apply_local(OperationKind::SetCoverArt {
            track_id: track_id.into(),
            blob_id: blob_id.into(),
        })
        .await
    }

    async fn apply_local(&self, kind: OperationKind) -> Result<ApplyOutcome, CatalogError> {
        let _guard = self.mutation_lock.lock().await;
        let state = self.read_state().await?;
        self.apply_locked(local_operation(&self.device_id, &state, kind))
            .await
    }

    async fn apply_locked(&self, operation: Operation) -> Result<ApplyOutcome, CatalogError> {
        let mut state = self.read_state().await?;

        match state.apply(&operation).map_err(CatalogError::Core)? {
            ApplyResult::Duplicate => Ok(ApplyOutcome::Duplicate),
            ApplyResult::Applied => match self
                .store
                .persist_applied(&operation, &state)
                .await
                .map_err(store_error_to_catalog_error)?
            {
                PersistOutcome::Applied => Ok(ApplyOutcome::Applied),
                PersistOutcome::Duplicate => Ok(ApplyOutcome::Duplicate),
            },
        }
    }

    async fn read_state(&self) -> Result<tape_core::CatalogState, CatalogError> {
        self.store
            .read_state()
            .await
            .map_err(store_error_to_catalog_error)
    }
}

impl<Store> CatalogEngine<Store>
where
    Store: CatalogStore + BlobStore,
{
    pub async fn playback_view(
        &self,
        track_id: &TrackId,
    ) -> Result<Option<TrackPlaybackView>, CatalogError> {
        let Some(track) = self.track(track_id).await? else {
            return Ok(None);
        };

        let playable_locally = match &track.source {
            TrackSource::LocalFile { .. } => true,
            TrackSource::CachedBlob { .. }
            | TrackSource::RemoteBlob { .. }
            | TrackSource::Missing => self
                .store
                .has_blob(&track.blob_id)
                .await
                .map_err(store_error_to_catalog_error)?,
        };

        Ok(Some(TrackPlaybackView {
            track,
            playable_locally,
        }))
    }
}

fn local_operation(
    device_id: &DeviceId,
    state: &tape_core::CatalogState,
    kind: OperationKind,
) -> Operation {
    Operation {
        id: OpId::new(
            device_id.clone(),
            state.clock.by_device.get(device_id).copied().unwrap_or_default() + 1,
        ),
        basis: state.clock.clone(),
        kind,
    }
}

fn store_error_to_catalog_error(error: StoreError) -> CatalogError {
    CatalogError::Store(error.message)
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use tape_store::{BlobCacheEntry, BlobCacheStatus, InMemoryStore, LibsqlStore, LibsqlStoreConfig};
    use tempfile::tempdir;

    #[tokio::test]
    async fn local_edits_generate_operations_and_update_snapshot() {
        let store = InMemoryStore::default();
        let catalog = CatalogEngine::new("desktop", store);

        catalog
            .register_track(TrackRegistration::minimal(
                "track-1",
                "blob-1",
                "Roxanne",
                "artist-1",
                "The Police",
                TrackSource::Missing,
            ))
            .await
            .unwrap();
        catalog
            .register_tag("tag-favorite", "favorite")
            .await
            .unwrap();
        catalog
            .add_tag_to_track("track-1", "tag-favorite")
            .await
            .unwrap();
        catalog.record_listen("track-1", 1).await.unwrap();
        catalog.record_listening_time("track-1", 240).await.unwrap();

        let track = catalog.track(&TrackId::from("track-1")).await.unwrap().unwrap();
        assert_eq!(track.tags, vec![TagId::from("tag-favorite")]);
        assert_eq!(track.listen_count, 1);
        assert_eq!(track.listening_seconds, 240);

        let local_operations = catalog.local_operations().await.unwrap();
        assert_eq!(local_operations.len(), 5);
        assert_eq!(local_operations[0].id.device_id, DeviceId::from("desktop"));
        assert_eq!(local_operations[4].id.sequence, 5);
    }

    #[tokio::test]
    async fn search_and_filter_cover_local_navigation() {
        let store = InMemoryStore::default();
        let catalog = CatalogEngine::new("desktop", store);

        catalog
            .register_track(TrackRegistration::minimal(
                "track-1",
                "blob-1",
                "Around the World",
                "artist-1",
                "Daft Punk",
                TrackSource::Missing,
            ))
            .await
            .unwrap();
        catalog
            .register_track(TrackRegistration::minimal(
                "track-2",
                "blob-2",
                "Digital Love",
                "artist-1",
                "Daft Punk",
                TrackSource::Missing,
            ))
            .await
            .unwrap();
        catalog.register_tag("tag-disco", "disco").await.unwrap();
        catalog
            .add_tag_to_track("track-2", "tag-disco")
            .await
            .unwrap();

        assert_eq!(catalog.search_tracks("world").await.unwrap().len(), 1);
        assert_eq!(catalog.search_tracks("daft").await.unwrap().len(), 2);
        assert_eq!(catalog.search_tracks("disco").await.unwrap().len(), 1);
        assert_eq!(
            catalog
                .tracks_with_tag(&TagId::from("tag-disco"))
                .await
                .unwrap()
                .len(),
            1
        );
        assert_eq!(catalog.list_tracks().await.unwrap().len(), 2);
        assert_eq!(catalog.list_tags().await.unwrap().len(), 1);
    }

    #[tokio::test]
    async fn removing_tag_builds_or_set_removal_from_current_state() {
        let store = InMemoryStore::default();
        let catalog = CatalogEngine::new("desktop", store);

        catalog
            .register_track(TrackRegistration::minimal(
                "track-1",
                "blob-1",
                "Track",
                "artist-1",
                "Artist 1",
                TrackSource::Missing,
            ))
            .await
            .unwrap();
        catalog.register_tag("tag-1", "favorite").await.unwrap();
        catalog.add_tag_to_track("track-1", "tag-1").await.unwrap();
        catalog.remove_tag_from_track("track-1", "tag-1").await.unwrap();

        let track = catalog.track(&TrackId::from("track-1")).await.unwrap().unwrap();
        assert!(track.tags.is_empty());
    }

    #[tokio::test]
    async fn playback_view_reports_local_availability() {
        let store = InMemoryStore::default();
        let blob = BlobCacheEntry {
            blob_id: BlobId::from("blob-1"),
            status: BlobCacheStatus::Present,
            local_path: Some(PathBuf::from("/cache/blob-1.flac")),
            size_bytes: Some(1234),
        };
        store.upsert_blob_entry(&blob).await.unwrap();

        let catalog = CatalogEngine::new("desktop", store);
        catalog
            .register_track(TrackRegistration::minimal(
                "track-1",
                "blob-1",
                "Playable",
                "artist-1",
                "Artist 1",
                TrackSource::CachedBlob {
                    blob_id: BlobId::from("blob-1"),
                },
            ))
            .await
            .unwrap();

        let view = catalog
            .playback_view(&TrackId::from("track-1"))
            .await
            .unwrap()
            .unwrap();
        assert!(view.playable_locally);
    }

    #[tokio::test]
    async fn state_survives_restart_with_libsql_store() {
        let directory = tempdir().unwrap();
        let database_path = directory.path().join("catalog.db");

        {
            let store = LibsqlStore::open(LibsqlStoreConfig::Local {
                path: database_path.clone(),
            })
            .await
            .unwrap();
            let catalog = CatalogEngine::new("desktop", store);
            catalog
                .register_track(TrackRegistration::minimal(
                    "track-1",
                    "blob-1",
                    "Persistent",
                    "artist-1",
                    "Artist 1",
                    TrackSource::Missing,
                ))
                .await
                .unwrap();
            catalog.register_tag("tag-1", "persistent").await.unwrap();
            catalog.add_tag_to_track("track-1", "tag-1").await.unwrap();
        }

        let reopened = LibsqlStore::open(LibsqlStoreConfig::Local { path: database_path })
            .await
            .unwrap();
        let rebuilt = reopened.rebuild_state_from_journal().await.unwrap();
        let catalog = CatalogEngine::new("desktop", reopened);
        let snapshot = catalog.snapshot().await.unwrap();

        assert_eq!(snapshot.tracks.len(), 1);
        assert_eq!(snapshot.tags.len(), 1);
        assert_eq!(snapshot.tracks[0].tags, vec![TagId::from("tag-1")]);
        assert_eq!(rebuilt.snapshot(), snapshot);
    }
}

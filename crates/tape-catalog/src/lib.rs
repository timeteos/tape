use tape_core::{ApplyResult, CatalogError as CoreCatalogError, CatalogSnapshot, Operation, Track};
use tape_store::{CatalogStore, PersistOutcome, StoreError};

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

pub struct CatalogEngine<Store> {
    store: Store,
}

impl<Store> CatalogEngine<Store>
where
    Store: CatalogStore,
{
    pub fn new(store: Store) -> Self {
        Self { store }
    }

    pub fn store(&self) -> &Store {
        &self.store
    }

    pub async fn apply(&self, operation: Operation) -> Result<ApplyOutcome, CatalogError> {
        let mut state = self
            .store
            .read_state()
            .await
            .map_err(store_error_to_catalog_error)?;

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

    pub async fn snapshot(&self) -> Result<CatalogSnapshot, CatalogError> {
        Ok(self
            .store
            .read_state()
            .await
            .map_err(store_error_to_catalog_error)?
            .snapshot())
    }

    pub async fn search_tracks(&self, query: &str) -> Result<Vec<Track>, CatalogError> {
        let query = query.trim().to_lowercase();
        let mut tracks = self.snapshot().await?.tracks;

        if query.is_empty() {
            return Ok(tracks);
        }

        tracks.retain(|track| {
            track.title.to_lowercase().contains(&query)
                || track.id.0.to_lowercase().contains(&query)
        });

        Ok(tracks)
    }
}

fn store_error_to_catalog_error(error: StoreError) -> CatalogError {
    CatalogError::Store(error.message)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tape_core::{
        ArtistId, DeviceId, OpId, OperationKind, Tag, TagId, TrackId, TrackSource, VersionVector,
    };
    use tape_store::InMemoryStore;

    #[tokio::test]
    async fn applying_the_same_operation_twice_is_idempotent() {
        let store = InMemoryStore::default();
        let catalog = CatalogEngine::new(store);
        let register_track = Operation {
            id: OpId::new(DeviceId::from("desktop"), 1),
            basis: VersionVector::default(),
            kind: OperationKind::RegisterTrack {
                track_id: TrackId::from("track-1"),
                title: "Roxanne".to_owned(),
                album_id: None,
                artist_id: ArtistId::from("artist-1"),
                source: TrackSource::Missing,
            },
        };

        assert_eq!(
            catalog.apply(register_track.clone()).await.unwrap(),
            ApplyOutcome::Applied
        );
        assert_eq!(
            catalog.apply(register_track).await.unwrap(),
            ApplyOutcome::Duplicate
        );
        assert_eq!(catalog.snapshot().await.unwrap().tracks.len(), 1);
    }

    #[tokio::test]
    async fn search_tracks_filters_materialized_state() {
        let store = InMemoryStore::default();
        let catalog = CatalogEngine::new(store);

        let register_track = Operation {
            id: OpId::new(DeviceId::from("desktop"), 1),
            basis: VersionVector::default(),
            kind: OperationKind::RegisterTrack {
                track_id: TrackId::from("track-1"),
                title: "Around the World".to_owned(),
                album_id: None,
                artist_id: ArtistId::from("artist-1"),
                source: TrackSource::Missing,
            },
        };
        let register_tag = Operation {
            id: OpId::new(DeviceId::from("desktop"), 2),
            basis: {
                let mut vv = VersionVector::default();
                vv.observe(&register_track.id);
                vv
            },
            kind: OperationKind::RegisterTag {
                tag: Tag {
                    id: TagId::from("tag-1"),
                    name: "electro".to_owned(),
                },
            },
        };

        catalog.apply(register_track).await.unwrap();
        catalog.apply(register_tag).await.unwrap();

        let results = catalog.search_tracks("world").await.unwrap();
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].title, "Around the World");
    }
}

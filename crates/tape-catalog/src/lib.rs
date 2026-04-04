use tape_core::{CatalogSnapshot, Operation, Track};
use tape_store::{MaterializedCatalogStore, OperationStore, StoreError};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CatalogError {
    Store(String),
}

pub struct CatalogEngine<Ops, Views> {
    operation_store: Ops,
    materialized_store: Views,
}

impl<Ops, Views> CatalogEngine<Ops, Views>
where
    Ops: OperationStore,
    Views: MaterializedCatalogStore,
{
    pub fn new(operation_store: Ops, materialized_store: Views) -> Self {
        Self {
            operation_store,
            materialized_store,
        }
    }

    pub fn apply(&mut self, operation: Operation) -> Result<(), CatalogError> {
        self.operation_store
            .append(operation)
            .map_err(store_error_to_catalog_error)
    }

    pub fn snapshot(&self) -> Result<CatalogSnapshot, CatalogError> {
        self.materialized_store
            .snapshot()
            .map_err(store_error_to_catalog_error)
    }

    pub fn search_tracks(&self, _query: &str) -> Result<Vec<Track>, CatalogError> {
        Ok(self.snapshot()?.tracks)
    }
}

fn store_error_to_catalog_error(error: StoreError) -> CatalogError {
    CatalogError::Store(error.message)
}


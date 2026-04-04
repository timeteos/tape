use std::collections::HashSet;

use tape_core::{BlobId, CatalogSnapshot, Operation, OpId};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoreError {
    pub message: String,
}

impl StoreError {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

pub trait OperationStore {
    fn append(&mut self, operation: Operation) -> Result<(), StoreError>;
    fn all(&self) -> Result<Vec<Operation>, StoreError>;
    fn contains_op(&self, op_id: &OpId) -> Result<bool, StoreError>;
}

pub trait MaterializedCatalogStore {
    fn snapshot(&self) -> Result<CatalogSnapshot, StoreError>;
}

pub trait BlobStore {
    fn has_blob(&self, blob_id: &BlobId) -> Result<bool, StoreError>;
}

#[derive(Debug, Clone, Default)]
pub struct InMemoryStore {
    operations: Vec<Operation>,
    seen_ops: HashSet<OpId>,
    snapshot: CatalogSnapshot,
    blobs: HashSet<BlobId>,
}

impl OperationStore for InMemoryStore {
    fn append(&mut self, operation: Operation) -> Result<(), StoreError> {
        self.seen_ops.insert(operation.id.clone());
        self.operations.push(operation);
        Ok(())
    }

    fn all(&self) -> Result<Vec<Operation>, StoreError> {
        Ok(self.operations.clone())
    }

    fn contains_op(&self, op_id: &OpId) -> Result<bool, StoreError> {
        Ok(self.seen_ops.contains(op_id))
    }
}

impl MaterializedCatalogStore for InMemoryStore {
    fn snapshot(&self) -> Result<CatalogSnapshot, StoreError> {
        Ok(self.snapshot.clone())
    }
}

impl BlobStore for InMemoryStore {
    fn has_blob(&self, blob_id: &BlobId) -> Result<bool, StoreError> {
        Ok(self.blobs.contains(blob_id))
    }
}


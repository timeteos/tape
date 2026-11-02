use tape_core::ops::{Author, Clock, DeviceId, Operation, OperationKind, Timestamp, WriteError};

use crate::library::{Applied, ApplyError, Library};
use crate::snapshot::Snapshot;

/// A device in tests: its library, the author of its operations, and its
/// log (every applied operation, in application order).
#[derive(Debug, Clone)]
pub struct Replica {
    author: Author,
    library: Library,
    log: Vec<Operation>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReplicaError {
    Write(WriteError),
    /// The operation does not apply, e.g. it edits a track this device does
    /// not have. Nothing was written.
    Apply(ApplyError),
}

impl Replica {
    pub fn new(device: DeviceId) -> Self {
        Self {
            author: Author::new(device),
            library: Library::new(),
            log: Vec::new(),
        }
    }

    pub fn device(&self) -> DeviceId {
        self.author.device()
    }

    pub fn library(&self) -> &Library {
        &self.library
    }

    pub fn snapshot(&self) -> Snapshot {
        self.library.snapshot()
    }

    pub fn applied(&self) -> &Clock {
        self.library.applied()
    }

    /// Every applied operation, in application order (a causal order).
    pub fn log(&self) -> &[Operation] {
        &self.log
    }

    /// A user action at wall-clock time `wall`: writes the operation (and an
    /// `Observed` if needed), applies them, and returns them.
    pub fn write(
        &mut self,
        wall: Timestamp,
        kind: OperationKind,
    ) -> Result<Vec<Operation>, ReplicaError> {
        let mut author = self.author.clone();
        let mut library = self.library.clone();
        let written = author.write(wall, kind).map_err(ReplicaError::Write)?;
        for operation in &written {
            library.apply(operation).map_err(ReplicaError::Apply)?;
        }
        self.author = author;
        self.library = library;
        self.log.extend(written.iter().cloned());
        Ok(written)
    }

    /// Apply an operation received from another device.
    pub fn receive(&mut self, operation: &Operation) -> Result<Applied, ApplyError> {
        let applied = self.library.apply(operation)?;
        if applied == Applied::Applied {
            self.author.observe(operation);
            self.log.push(operation.clone());
        }
        Ok(applied)
    }

    /// The operations of this log that `known` does not contain, in causal
    /// order.
    pub fn missing_for(&self, known: &Clock) -> Vec<Operation> {
        self.log
            .iter()
            .filter(|operation| !known.contains(operation.id))
            .cloned()
            .collect()
    }
}

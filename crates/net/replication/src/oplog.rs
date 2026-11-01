//! The storage the protocol needs: an operation log with a clock.
//!
//! The protocol never sees business tables (ADR 0001). The app provides an
//! adapter from the SQLite catalog to [`OpLog`]; tests use [`MemoryLog`].

use std::fmt;
use std::future::Future;
use std::sync::{Mutex, MutexGuard};

use tape_core::DeviceId;

use tape_core::legacy::{OpId, Operation, OperationKind, VersionVector};

use crate::causal::{Readiness, readiness};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogError(pub String);

impl fmt::Display for LogError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for LogError {}

/// A page of operations returned by [`OpLog::missing_from`].
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Page {
    pub operations: Vec<Operation>,
    /// More operations are missing beyond this page.
    pub more: bool,
}

/// An append-only operation log.
///
/// Contract, relied upon by the protocol:
/// - the log is prefix-closed per author (enforced by the protocol, which
///   only appends causally ready operations);
/// - `append` is atomic and skips operations already present, because two
///   syncs running at the same time may deliver the same operations;
/// - `missing_from` returns operations in causal order (any order in which
///   they were appended is one; [`crate::causal::causal_sort`] gives another).
pub trait OpLog: Send + Sync + 'static {
    /// The last sequence number this log holds from each device: "everything
    /// up to the laptop's 42nd operation and the phone's 17th". Because logs
    /// have no gaps (see the trait docs), this one small map describes the
    /// whole log, and a peer sends only what comes after it.
    fn clock(&self) -> impl Future<Output = Result<VersionVector, LogError>> + Send;

    /// Up to `limit` operations not contained in `known`, in causal order.
    fn missing_from(
        &self,
        known: &VersionVector,
        limit: usize,
    ) -> impl Future<Output = Result<Page, LogError>> + Send;

    /// Append operations received from a peer, in the given (causal) order,
    /// skipping the ones already present.
    fn append(
        &self,
        operations: Vec<Operation>,
    ) -> impl Future<Output = Result<(), LogError>> + Send;
}

/// In-memory [`OpLog`] for tests and simulations.
///
/// It checks causality on every append and fails loudly on a violation, so
/// a protocol bug that delivers operations out of order cannot go unnoticed.
pub struct MemoryLog {
    device: DeviceId,
    inner: Mutex<MemoryLogInner>,
}

#[derive(Default)]
struct MemoryLogInner {
    /// In application order, which is a causal order.
    operations: Vec<Operation>,
    clock: VersionVector,
}

impl MemoryLog {
    pub fn new(device: impl Into<DeviceId>) -> Self {
        Self {
            device: device.into(),
            inner: Mutex::new(MemoryLogInner::default()),
        }
    }

    /// Create a local operation on top of everything this log has seen.
    pub fn record(&self, kind: OperationKind) -> Operation {
        let mut inner = self.lock();
        let sequence = inner
            .clock
            .by_device
            .get(&self.device)
            .copied()
            .unwrap_or(0)
            + 1;
        let operation = Operation {
            id: OpId::new(self.device.clone(), sequence),
            basis: inner.clock.clone(),
            kind,
        };
        inner.clock.observe(&operation.id);
        inner.operations.push(operation.clone());
        operation
    }

    /// All operations, in the order they were applied.
    pub fn operations(&self) -> Vec<Operation> {
        self.lock().operations.clone()
    }

    pub fn current_clock(&self) -> VersionVector {
        self.lock().clock.clone()
    }

    fn lock(&self) -> MutexGuard<'_, MemoryLogInner> {
        self.inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

impl OpLog for MemoryLog {
    async fn clock(&self) -> Result<VersionVector, LogError> {
        Ok(self.current_clock())
    }

    async fn missing_from(&self, known: &VersionVector, limit: usize) -> Result<Page, LogError> {
        let inner = self.lock();
        // A subsequence of a causal order is still a causal order.
        let mut missing = inner
            .operations
            .iter()
            .filter(|operation| !known.contains(&operation.id));
        let operations: Vec<Operation> = missing.by_ref().take(limit).cloned().collect();
        Ok(Page {
            operations,
            more: missing.next().is_some(),
        })
    }

    async fn append(&self, operations: Vec<Operation>) -> Result<(), LogError> {
        let mut inner = self.lock();
        let mut staged = inner.clock.clone();
        for operation in &operations {
            match readiness(&staged, operation) {
                Readiness::Ready => staged.observe(&operation.id),
                Readiness::Duplicate => {}
                other => {
                    return Err(LogError(format!(
                        "causality violation: {}:{} appended while {other:?}",
                        operation.id.device_id.0, operation.id.sequence
                    )));
                }
            }
        }
        for operation in operations {
            if !inner.clock.contains(&operation.id) {
                inner.clock.observe(&operation.id);
                inner.operations.push(operation);
            }
        }
        Ok(())
    }
}

//! The storage the protocol needs: an operation log with a clock.
//!
//! The protocol never sees business tables (ADR 0001). The app provides an
//! adapter from the SQLite catalog to [`OpLog`]; tests use [`MemoryLog`].

use std::fmt;
use std::future::Future;
use std::sync::{Mutex, MutexGuard};

use tape_core::ops::{
    Author, Clock, DeviceId, Operation, OperationKind, Readiness, Timestamp, WriteError, readiness,
};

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
/// - `missing_from` returns operations in causal order (the order in which
///   they were appended is one).
pub trait OpLog: Send + Sync + 'static {
    /// The last sequence number this log holds from each device: "everything
    /// up to the laptop's 42nd operation and the phone's 17th". Because logs
    /// have no gaps (see the trait docs), this one small map describes the
    /// whole log, and a peer sends only what comes after it.
    fn clock(&self) -> impl Future<Output = Result<Clock, LogError>> + Send;

    /// Up to `limit` operations not contained in `known`, in causal order.
    fn missing_from(
        &self,
        known: &Clock,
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
/// Local operations are written through an [`Author`], so `Observed`
/// operations and timestamps are produced as on a real device.
pub struct MemoryLog {
    inner: Mutex<MemoryLogInner>,
}

struct MemoryLogInner {
    author: Author,
    /// In application order, which is a causal order.
    operations: Vec<Operation>,
    /// A fake wall clock: one millisecond per local operation.
    wall: u64,
}

impl MemoryLog {
    pub fn new(device: DeviceId) -> Self {
        Self {
            inner: Mutex::new(MemoryLogInner {
                author: Author::new(device),
                operations: Vec::new(),
                wall: 1_000,
            }),
        }
    }

    /// A local user action. Returns what was appended: an `Observed` first
    /// if this log received operations since its previous local one, then
    /// the operation.
    pub fn write(&self, kind: OperationKind) -> Result<Vec<Operation>, WriteError> {
        let mut inner = self.lock();
        inner.wall += 1;
        let wall = Timestamp(inner.wall);
        let written = inner.author.write(wall, kind)?;
        inner.operations.extend(written.iter().cloned());
        Ok(written)
    }

    /// Set the fake wall clock, in milliseconds (it advances by one per
    /// local operation).
    pub fn set_wall(&self, ms: u64) {
        self.lock().wall = ms;
    }

    /// All operations, in the order they were applied.
    pub fn operations(&self) -> Vec<Operation> {
        self.lock().operations.clone()
    }

    pub fn current_clock(&self) -> Clock {
        self.lock().author.applied().clone()
    }

    fn lock(&self) -> MutexGuard<'_, MemoryLogInner> {
        self.inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

impl OpLog for MemoryLog {
    async fn clock(&self) -> Result<Clock, LogError> {
        Ok(self.current_clock())
    }

    async fn missing_from(&self, known: &Clock, limit: usize) -> Result<Page, LogError> {
        let inner = self.lock();
        // A subsequence of a causal order is still a causal order.
        let mut missing = inner
            .operations
            .iter()
            .filter(|operation| !known.contains(operation.id));
        let operations: Vec<Operation> = missing.by_ref().take(limit).cloned().collect();
        Ok(Page {
            operations,
            more: missing.next().is_some(),
        })
    }

    async fn append(&self, operations: Vec<Operation>) -> Result<(), LogError> {
        let mut inner = self.lock();
        let mut staged = inner.author.applied().clone();
        for operation in &operations {
            match readiness(&staged, operation) {
                Readiness::Ready => staged.observe(operation.id),
                Readiness::Duplicate => {}
                other => {
                    return Err(LogError(format!(
                        "causality violation: {} appended while {other:?}",
                        operation.id
                    )));
                }
            }
        }
        for operation in operations {
            if !inner.author.applied().contains(operation.id) {
                inner.author.observe(&operation);
                inner.operations.push(operation);
            }
        }
        Ok(())
    }
}

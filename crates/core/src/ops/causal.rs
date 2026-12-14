//! The receiving side: when an operation can be applied, and what its author
//! had seen when writing it.
//!
//! Operations carry no basis. An operation's basis is its author's latest
//! `Observed` clock plus the author's own previous operations, so:
//! - an operation is ready once its author's previous operation is applied,
//!   and an `Observed` once its clock is covered;
//! - by induction, every operation is then applied after its whole basis, and
//!   every device's log has no gaps.

use std::collections::{BTreeMap, BTreeSet};

use super::clock::Clock;
use super::ids::DeviceId;
use super::operation::{InvalidOperation, Operation, OperationKind};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Readiness {
    /// Already applied.
    Duplicate,
    /// Can be applied now.
    Ready,
    /// Something it depends on is not applied yet.
    Missing,
    /// Can never be applied.
    Invalid(InvalidOperation),
}

/// Whether `operation` can be applied on top of the operations in `applied`.
pub fn readiness(applied: &Clock, operation: &Operation) -> Readiness {
    if let Err(error) = operation.validate() {
        return Readiness::Invalid(error);
    }
    if applied.contains(operation.id) {
        return Readiness::Duplicate;
    }
    if applied.get(operation.author()) != operation.id.sequence - 1 {
        return Readiness::Missing;
    }
    if let OperationKind::Observed { clock } = &operation.kind
        && !applied.covers(clock)
    {
        return Readiness::Missing;
    }
    Readiness::Ready
}

/// Each author's latest `Observed` clock, which is what is needed to know
/// what an operation's author had seen.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Bases {
    observed: BTreeMap<DeviceId, Clock>,
}

impl Bases {
    pub fn new() -> Self {
        Self::default()
    }

    /// What the author of `operation` had seen when writing it. Valid for an
    /// operation that is ready, before [`Bases::record`] is called for it.
    pub fn basis(&self, operation: &Operation) -> Clock {
        let author = operation.author();
        let mut basis = self.observed.get(&author).cloned().unwrap_or_default();
        basis.set(author, operation.id.sequence - 1);
        basis
    }

    /// Call after applying `operation`, in application order.
    pub fn record(&mut self, operation: &Operation) {
        if let OperationKind::Observed { clock } = &operation.kind {
            self.observed.insert(operation.author(), clock.clone());
        }
    }
}

/// The result of [`causal_order`].
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Ordered {
    /// Operations that can be applied in this order on top of the clock.
    pub ready: Vec<Operation>,
    /// Operations whose dependencies are neither applied nor in the batch, or
    /// that are invalid.
    pub blocked: Vec<Operation>,
}

/// Order a batch of operations so that each one is ready when its turn
/// comes, on top of `applied`. Duplicates (already applied, or repeated in
/// the batch) are dropped. Deterministic.
pub fn causal_order(applied: &Clock, operations: Vec<Operation>) -> Ordered {
    let mut queues: BTreeMap<DeviceId, BTreeMap<u32, Operation>> = BTreeMap::new();
    for operation in operations {
        if !applied.contains(operation.id) {
            queues
                .entry(operation.author())
                .or_default()
                .entry(operation.id.sequence)
                .or_insert(operation);
        }
    }
    let mut clock = applied.clone();
    let mut ordered = Ordered::default();
    let mut progress = true;
    while progress {
        progress = false;
        for queue in queues.values_mut() {
            while let Some(entry) = queue.first_entry() {
                if readiness(&clock, entry.get()) != Readiness::Ready {
                    break;
                }
                let operation = entry.remove();
                clock.observe(operation.id);
                ordered.ready.push(operation);
                progress = true;
            }
        }
    }
    let blocked: BTreeSet<_> = queues.keys().copied().collect();
    for author in blocked {
        if let Some(queue) = queues.remove(&author) {
            ordered.blocked.extend(queue.into_values());
        }
    }
    ordered
}

#[cfg(test)]
mod tests;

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

    pub fn latest_observed(&self, author: DeviceId) -> Option<&Clock> {
        self.observed.get(&author)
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
mod tests {
    use super::*;
    use crate::ops::{OpId, TagId, Timestamp};

    const LAPTOP: DeviceId = DeviceId(1);
    const PHONE: DeviceId = DeviceId(2);

    fn op(device: DeviceId, sequence: u32, kind: OperationKind) -> Operation {
        Operation {
            id: OpId::new(device, sequence),
            timestamp: Timestamp(u64::from(sequence)),
            kind,
        }
    }

    fn tag(device: DeviceId, sequence: u32) -> Operation {
        op(
            device,
            sequence,
            OperationKind::RegisterTag { name: "t".into() },
        )
    }

    fn observed(device: DeviceId, sequence: u32, entries: &[(DeviceId, u32)]) -> Operation {
        let clock = entries.iter().copied().collect();
        op(device, sequence, OperationKind::Observed { clock })
    }

    #[test]
    fn an_operation_waits_for_its_authors_previous_one() {
        let applied: Clock = [(LAPTOP, 1)].into_iter().collect();
        assert_eq!(readiness(&applied, &tag(LAPTOP, 2)), Readiness::Ready);
        assert_eq!(readiness(&applied, &tag(LAPTOP, 3)), Readiness::Missing);
        assert_eq!(readiness(&applied, &tag(LAPTOP, 1)), Readiness::Duplicate);
    }

    #[test]
    fn observed_waits_until_its_clock_is_covered() {
        let applied: Clock = [(PHONE, 3)].into_iter().collect();
        let behind = observed(LAPTOP, 1, &[(PHONE, 4)]);
        assert_eq!(readiness(&applied, &behind), Readiness::Missing);
        let covered = observed(LAPTOP, 1, &[(PHONE, 3)]);
        assert_eq!(readiness(&applied, &covered), Readiness::Ready);
    }

    #[test]
    fn observed_cannot_list_its_own_author() {
        let invalid = observed(LAPTOP, 2, &[(LAPTOP, 1)]);
        assert!(matches!(
            readiness(&Clock::new(), &invalid),
            Readiness::Invalid(InvalidOperation::ObservedOwnOperations)
        ));
    }

    /// The example of docs/operations.md: the basis of laptop/5 comes from
    /// the Observed at laptop/3, not from what the laptop knows later.
    #[test]
    fn the_basis_comes_from_the_authors_latest_observed() {
        let log = [
            tag(LAPTOP, 1),
            tag(LAPTOP, 2),
            observed(LAPTOP, 3, &[(PHONE, 40)]),
            tag(LAPTOP, 4),
            op(
                LAPTOP,
                5,
                OperationKind::DeleteTag {
                    tag: TagId(OpId::new(LAPTOP, 1)),
                },
            ),
            observed(LAPTOP, 6, &[(PHONE, 52)]),
            tag(LAPTOP, 7),
        ];
        let mut bases = Bases::new();
        let mut seen = Vec::new();
        for operation in &log {
            seen.push(bases.basis(operation));
            bases.record(operation);
        }
        let expected: Clock = [(PHONE, 40), (LAPTOP, 4)].into_iter().collect();
        assert_eq!(seen[4], expected);
        let later: Clock = [(PHONE, 52), (LAPTOP, 6)].into_iter().collect();
        assert_eq!(seen[6], later);
        // Before any Observed, only the author's own operations.
        assert_eq!(seen[1], [(LAPTOP, 1)].into_iter().collect());
    }

    #[test]
    fn causal_order_sorts_a_shuffled_batch() {
        let batch = vec![
            tag(LAPTOP, 2),
            observed(LAPTOP, 3, &[(PHONE, 1)]),
            tag(PHONE, 1),
            tag(LAPTOP, 1),
            tag(LAPTOP, 1),
            tag(PHONE, 3),
        ];
        let ordered = causal_order(&Clock::new(), batch);
        let ids: Vec<_> = ordered.ready.iter().map(|op| op.id).collect();
        assert_eq!(
            ids,
            vec![
                OpId::new(LAPTOP, 1),
                OpId::new(LAPTOP, 2),
                OpId::new(PHONE, 1),
                OpId::new(LAPTOP, 3),
            ]
        );
        // phone/3 needs phone/2, which is not in the batch.
        assert_eq!(ordered.blocked.len(), 1);
        assert_eq!(ordered.blocked[0].id, OpId::new(PHONE, 3));
    }
}

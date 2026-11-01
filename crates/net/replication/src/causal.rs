//! Which operations of a received page can be appended.
//!
//! The readiness rule itself is in [`tape_core::ops::readiness`]: an
//! operation is ready once its author's previous operation is applied, and an
//! `Observed` once its clock is covered.

use tape_core::ops::{
    Clock, OpId, Operation, OperationKind, Readiness, Timestamp, is_from_the_future, readiness,
};

/// The result of [`select_ready`].
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Selection {
    /// Operations to append, in order. Each is ready once the previous ones
    /// are appended.
    pub ready: Vec<Operation>,
    /// Operations held back: dated too far in the future (their author's
    /// clock or ours is wrong), or depending on one that is. They are
    /// treated as not received; this clock lists the latest held back from
    /// each device, so that the rest of the sync can skip them.
    pub held: Clock,
    /// The first operation that could not be appended for another reason
    /// (missing dependencies, invalid), if any. Selection stops there:
    /// later operations may depend on it.
    pub stopped_at: Option<OpId>,
}

/// Walk `operations` in order and keep those that can be appended on top of
/// `applied`, skipping duplicates and holding back operations dated more
/// than a day after `now` (this device's clock) with what depends on them.
/// `held` lists what was already held back earlier in the same sync.
pub fn select_ready(
    applied: &Clock,
    held: Clock,
    operations: Vec<Operation>,
    now: Timestamp,
) -> Selection {
    let mut clock = applied.clone();
    let mut selection = Selection {
        held,
        ..Selection::default()
    };
    for operation in operations {
        match readiness(&clock, &operation) {
            Readiness::Duplicate => {}
            Readiness::Ready if is_from_the_future(&operation, now) => {
                selection.held.observe(operation.id);
            }
            Readiness::Ready => {
                clock.observe(operation.id);
                selection.ready.push(operation);
            }
            Readiness::Missing if ready_once_held_are(&clock, &selection.held, &operation) => {
                selection.held.observe(operation.id);
            }
            Readiness::Missing | Readiness::Invalid(_) => {
                selection.stopped_at = Some(operation.id);
                break;
            }
        }
    }
    selection
}

/// The operation would be ready if the held-back operations were applied.
fn ready_once_held_are(applied: &Clock, held: &Clock, operation: &Operation) -> bool {
    let known = |device| applied.get(device).max(held.get(device));
    if known(operation.author()) + 1 != operation.id.sequence {
        return false;
    }
    match &operation.kind {
        OperationKind::Observed { clock } => clock
            .iter()
            .all(|(device, sequence)| sequence <= known(device)),
        _ => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tape_core::ops::{DeviceId, MAX_CLOCK_LEAD_MS};

    const A: DeviceId = DeviceId(1);
    const B: DeviceId = DeviceId(2);

    const C: DeviceId = DeviceId(3);
    const NOW: Timestamp = Timestamp(1_000_000_000);
    const FUTURE: Timestamp = Timestamp(NOW.0 + MAX_CLOCK_LEAD_MS + 1);

    fn op(device: DeviceId, sequence: u32) -> Operation {
        Operation {
            id: OpId::new(device, sequence),
            timestamp: Timestamp(u64::from(sequence)),
            kind: OperationKind::RegisterTag { name: "t".into() },
        }
    }

    fn at(timestamp: Timestamp, operation: Operation) -> Operation {
        Operation {
            timestamp,
            ..operation
        }
    }

    fn observed(device: DeviceId, sequence: u32, clock: &[(DeviceId, u32)]) -> Operation {
        Operation {
            id: OpId::new(device, sequence),
            timestamp: Timestamp(u64::from(sequence)),
            kind: OperationKind::Observed {
                clock: clock.iter().copied().collect(),
            },
        }
    }

    #[test]
    fn operations_from_the_future_are_held_back_with_what_depends_on_them() {
        let operations = vec![
            op(A, 1),
            at(FUTURE, op(B, 1)),              // B's clock is wrong
            op(B, 2),                          // follows a held operation
            observed(C, 1, &[(A, 1), (B, 2)]), // C saw B's held operations
            op(C, 2),
            op(A, 2), // unrelated: still appended
        ];
        let selection = select_ready(&Clock::new(), Clock::new(), operations, NOW);
        let ids: Vec<_> = selection.ready.iter().map(|op| op.id).collect();
        assert_eq!(ids, vec![OpId::new(A, 1), OpId::new(A, 2)]);
        let held: Clock = [(B, 2), (C, 2)].into_iter().collect();
        assert_eq!(selection.held, held);
        assert_eq!(selection.stopped_at, None);
    }

    #[test]
    fn an_operation_one_day_ahead_is_accepted() {
        let operation = at(Timestamp(NOW.0 + MAX_CLOCK_LEAD_MS), op(A, 1));
        let selection = select_ready(&Clock::new(), Clock::new(), vec![operation], NOW);
        assert_eq!(selection.ready.len(), 1);
        assert!(selection.held.is_empty());
    }

    #[test]
    fn a_gap_after_a_held_operation_still_stops_the_selection() {
        let operations = vec![at(FUTURE, op(A, 1)), op(A, 3)];
        let selection = select_ready(&Clock::new(), Clock::new(), operations, NOW);
        assert!(selection.ready.is_empty());
        assert_eq!(selection.stopped_at, Some(OpId::new(A, 3)));
    }

    #[test]
    fn selection_stops_at_the_first_operation_that_is_not_ready() {
        let operations = vec![
            op(A, 1),
            op(A, 1), // duplicate within the batch
            op(B, 1),
            op(B, 3), // missing b/2
            op(A, 2), // ready, but after the stop
        ];
        let selection = select_ready(&Clock::new(), Clock::new(), operations, NOW);
        let ids: Vec<_> = selection.ready.iter().map(|op| op.id).collect();
        assert_eq!(ids, vec![OpId::new(A, 1), OpId::new(B, 1)]);
        assert_eq!(selection.stopped_at, Some(OpId::new(B, 3)));
    }
}

//! Which operations of a received page can be appended.
//!
//! The readiness rule itself is in [`tape_core::ops::readiness`]: an
//! operation is ready once its author's previous operation is applied, and an
//! `Observed` once its clock is covered.

use tape_core::ops::{Clock, OpId, Operation, Readiness, readiness};

/// The result of [`select_ready`].
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Selection {
    /// Operations to append, in order. Each is ready once the previous ones
    /// are appended.
    pub ready: Vec<Operation>,
    /// The first operation that could not be appended, if any. Selection
    /// stops there: later operations may depend on it.
    pub stopped_at: Option<OpId>,
}

/// Walk `operations` in order and keep the prefix that can be appended on
/// top of `applied`, skipping duplicates.
pub fn select_ready(applied: &Clock, operations: Vec<Operation>) -> Selection {
    let mut clock = applied.clone();
    let mut selection = Selection::default();
    for operation in operations {
        match readiness(&clock, &operation) {
            Readiness::Duplicate => {}
            Readiness::Ready => {
                clock.observe(operation.id);
                selection.ready.push(operation);
            }
            Readiness::Missing | Readiness::Invalid(_) => {
                selection.stopped_at = Some(operation.id);
                break;
            }
        }
    }
    selection
}

#[cfg(test)]
mod tests {
    use super::*;
    use tape_core::ops::{DeviceId, OperationKind, Timestamp};

    const A: DeviceId = DeviceId(1);
    const B: DeviceId = DeviceId(2);

    fn op(device: DeviceId, sequence: u32) -> Operation {
        Operation {
            id: OpId::new(device, sequence),
            timestamp: Timestamp(u64::from(sequence)),
            kind: OperationKind::RegisterTag { name: "t".into() },
        }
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
        let selection = select_ready(&Clock::new(), operations);
        let ids: Vec<_> = selection.ready.iter().map(|op| op.id).collect();
        assert_eq!(ids, vec![OpId::new(A, 1), OpId::new(B, 1)]);
        assert_eq!(selection.stopped_at, Some(OpId::new(B, 3)));
    }
}

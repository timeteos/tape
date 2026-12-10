use super::*;
use crate::ops::{BlobId, Cover, OpId, TagId, Timestamp};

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
        OperationKind::RegisterTag {
            name: "t".into(),
            image: Cover {
                blob: BlobId([5; 32]),
                size: 77,
            },
        },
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

/// The example of ADR 0001: the basis of laptop/5 comes from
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

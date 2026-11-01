//! Causal delivery rules. Pure functions, no I/O.
//!
//! An operation's `basis` is the clock of its author when it was created, so
//! it names the operation's whole causal past. An operation may be applied
//! once that past is applied. Enforcing this also keeps every device's log
//! *prefix-closed* (device `d` holds operations `1..=n` of every author, with
//! no gaps), which is what makes `VersionVector::contains` (a per-author
//! maximum) a correct membership test.

use tape_core::legacy::{OpId, Operation, VersionVector};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Readiness {
    /// Already applied.
    Duplicate,
    /// Can be applied now.
    Ready,
    /// Some of its causal past is not applied yet.
    Missing,
    /// Can never be applied.
    Invalid(String),
}

/// Whether `operation` can be applied on top of `clock`.
pub fn readiness(clock: &VersionVector, operation: &Operation) -> Readiness {
    if let Err(error) = operation.validate() {
        return Readiness::Invalid(format!("{error:?}"));
    }
    let author = &operation.id.device_id;
    let previous = operation.id.sequence - 1;
    if operation.basis.by_device.get(author).copied().unwrap_or(0) != previous {
        return Readiness::Invalid(format!(
            "operation {}:{} does not depend on its author's previous operation",
            author.0, operation.id.sequence
        ));
    }
    if clock.contains(&operation.id) {
        return Readiness::Duplicate;
    }
    let applied = clock.by_device.get(author).copied().unwrap_or(0);
    if applied == previous && clock.dominates(&operation.basis) {
        Readiness::Ready
    } else {
        Readiness::Missing
    }
}

/// The result of [`select_ready`].
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Selection {
    /// Operations to apply, in order. Each is ready once the previous ones
    /// are applied.
    pub ready: Vec<Operation>,
    /// The first operation that could not be applied, if any. Selection
    /// stops there: later operations may depend on it.
    pub stopped_at: Option<OpId>,
}

/// Walk `operations` in order and keep the prefix that can be applied on top
/// of `clock`, skipping duplicates.
pub fn select_ready(clock: &VersionVector, operations: Vec<Operation>) -> Selection {
    let mut clock = clock.clone();
    let mut selection = Selection::default();
    for operation in operations {
        match readiness(&clock, &operation) {
            Readiness::Duplicate => {}
            Readiness::Ready => {
                clock.observe(&operation.id);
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

/// Sort operations into a causal order (every operation after its causal
/// past), deterministically.
///
/// If `x` is in `y`'s causal past then `y.basis` contains `x.basis` plus `x`
/// itself, so the total of `y.basis` is strictly larger. Sorting by that
/// total (then by id, for determinism) is therefore a causal order. Storage
/// can index this total to serve operations in causal order cheaply.
pub fn causal_sort(operations: &mut [Operation]) {
    operations.sort_by(|a, b| {
        basis_weight(&a.basis)
            .cmp(&basis_weight(&b.basis))
            .then_with(|| a.id.cmp(&b.id))
    });
}

/// Sum of a clock's counters: the number of operations it covers.
pub fn basis_weight(clock: &VersionVector) -> u64 {
    clock.by_device.values().sum()
}

#[cfg(test)]
mod tests {
    use super::*;
    use tape_core::legacy::OperationKind;
    use tape_core::{DeviceId, TrackId};
    use tape_network::sim::SimRng;

    fn op(author: &str, sequence: u64, basis: &[(&str, u64)]) -> Operation {
        let mut clock = VersionVector::default();
        for (device, seq) in basis {
            clock.observe(&OpId::new(*device, *seq));
        }
        Operation {
            id: OpId::new(author, sequence),
            basis: clock,
            kind: OperationKind::RecordListen {
                track_id: TrackId::from("t"),
                count: 1,
            },
        }
    }

    fn clock(entries: &[(&str, u64)]) -> VersionVector {
        let mut clock = VersionVector::default();
        for (device, seq) in entries {
            clock.observe(&OpId::new(*device, *seq));
        }
        clock
    }

    #[test]
    fn readiness_requires_the_whole_causal_past() {
        let b1 = op("b", 1, &[("a", 2)]);
        assert_eq!(readiness(&clock(&[("a", 2)]), &b1), Readiness::Ready);
        assert_eq!(readiness(&clock(&[("a", 1)]), &b1), Readiness::Missing);
        assert_eq!(
            readiness(&clock(&[("a", 2), ("b", 1)]), &b1),
            Readiness::Duplicate
        );
    }

    #[test]
    fn readiness_refuses_gaps_in_an_authors_log() {
        // a:3 arriving while a:2 is missing would make the clock claim a:2.
        let a3 = op("a", 3, &[("a", 2)]);
        assert_eq!(readiness(&clock(&[("a", 1)]), &a3), Readiness::Missing);
        // An operation that skips its author's previous one is never valid.
        let skipping = op("a", 3, &[("a", 1)]);
        assert!(matches!(
            readiness(&clock(&[("a", 2)]), &skipping),
            Readiness::Invalid(_)
        ));
    }

    #[test]
    fn selection_stops_at_the_first_operation_that_is_not_ready() {
        let operations = vec![
            op("a", 1, &[]),
            op("a", 1, &[]), // duplicate within the batch
            op("b", 1, &[("a", 1)]),
            op("c", 1, &[("x", 1)]), // missing x:1
            op("a", 2, &[("a", 1)]), // ready, but after the stop
        ];
        let selection = select_ready(&VersionVector::default(), operations);
        let ids: Vec<_> = selection.ready.iter().map(|op| op.id.clone()).collect();
        assert_eq!(ids, vec![OpId::new("a", 1), OpId::new("b", 1)]);
        assert_eq!(selection.stopped_at, Some(OpId::new("c", 1)));
    }

    /// Generate a random causal history: devices create operations on top of
    /// what they have seen, and randomly learn each other's operations.
    fn random_history(rng: &mut SimRng, devices: usize, steps: usize) -> Vec<Operation> {
        let names: Vec<String> = (0..devices).map(|i| format!("d{i}")).collect();
        let mut seen: Vec<VersionVector> = vec![VersionVector::default(); devices];
        let mut all = Vec::new();
        for _ in 0..steps {
            let device = rng.below(devices);
            if rng.chance(0.6) {
                let author = DeviceId::from(names[device].as_str());
                let sequence = seen[device].by_device.get(&author).copied().unwrap_or(0) + 1;
                let operation = Operation {
                    id: OpId::new(names[device].as_str(), sequence),
                    basis: seen[device].clone(),
                    kind: OperationKind::RecordListen {
                        track_id: TrackId::from("t"),
                        count: 1,
                    },
                };
                seen[device].observe(&operation.id);
                all.push(operation);
            } else {
                let other = rng.below(devices);
                let learned = seen[other].clone();
                seen[device].merge(&learned);
            }
        }
        all
    }

    #[test]
    fn causal_sort_orders_any_shuffled_history_causally() {
        let mut rng = SimRng::new(42);
        for _ in 0..200 {
            let mut operations = random_history(&mut rng, 4, 60);
            for i in (1..operations.len()).rev() {
                operations.swap(i, rng.below(i + 1));
            }
            causal_sort(&mut operations);
            let count = operations.len();
            let selection = select_ready(&VersionVector::default(), operations);
            assert_eq!(selection.stopped_at, None);
            assert_eq!(selection.ready.len(), count);
        }
    }
}

//! The writing side: numbering a device's operations, setting their hybrid
//! timestamps, and inserting `Observed` operations when needed.

use std::fmt;

use super::clock::{Clock, Timestamp};
use super::ids::{DeviceId, OpId};
use super::operation::{Operation, OperationKind};

/// How far ahead of a device's clock an operation may be dated. Beyond it,
/// one of the two clocks is wrong:
/// - a device does not apply an operation dated further ahead of its clock
///   (see [`is_from_the_future`]): it holds it back until its own clock
///   catches up, so a device whose clock says 2030 cannot win every edit;
/// - a device refuses to write when the highest timestamp it has seen is
///   further ahead of its clock, since its timestamps would be dragged along.
pub const MAX_CLOCK_LEAD_MS: u64 = 24 * 60 * 60 * 1000;

/// The operation is dated more than [`MAX_CLOCK_LEAD_MS`] after `wall`, this
/// device's clock. Receivers hold it back, with everything that depends on
/// it, and tell the user which device's clock looks wrong.
///
/// This depends on the receiver's clock, so devices may disagree for a while
/// on whether an operation is applicable. They never diverge: an operation
/// held back is treated as not received yet, and every device accepts it
/// once its clock reaches the operation's date minus the allowed lead.
pub fn is_from_the_future(operation: &Operation, wall: Timestamp) -> bool {
    operation.timestamp.0 > wall.0.saturating_add(MAX_CLOCK_LEAD_MS)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WriteError {
    /// The highest timestamp seen is more than [`MAX_CLOCK_LEAD_MS`] ahead of
    /// this device's clock.
    ClockBehind { seen: Timestamp, wall: Timestamp },
    /// This device wrote `u32::MAX` operations in this library.
    SequenceExhausted,
}

impl fmt::Display for WriteError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ClockBehind { seen, wall } => write!(
                f,
                "this device's clock ({} ms) is more than a day behind an operation it has \
                 seen ({} ms): either this clock is wrong, or it was wrong when this device \
                 wrote that operation",
                wall.0, seen.0
            ),
            Self::SequenceExhausted => f.write_str("this device cannot write more operations"),
        }
    }
}

impl std::error::Error for WriteError {}

/// Writes one device's operations in one library.
///
/// It must be told about every operation applied on this device that it did
/// not write itself ([`Author::observe`]), so that timestamps stay above
/// everything seen and `Observed` operations are written when needed.
#[derive(Debug, Clone)]
pub struct Author {
    device: DeviceId,
    /// Every operation applied on this device, including its own.
    applied: Clock,
    /// The clock of this device's latest `Observed` (other devices only),
    /// and that operation's sequence.
    last_observed: Clock,
    last_observed_sequence: u32,
    /// Highest timestamp seen or written.
    latest: Timestamp,
}

impl Author {
    /// A device that has not written or seen anything in this library yet.
    pub fn new(device: DeviceId) -> Self {
        Self {
            device,
            applied: Clock::new(),
            last_observed: Clock::new(),
            last_observed_sequence: 0,
            latest: Timestamp(0),
        }
    }

    /// An author for a device that already has operations in this library,
    /// from what its storage knows: every applied operation (`applied`), its
    /// own latest `Observed` (clock and sequence, if any), and the highest
    /// timestamp among applied operations.
    pub fn restore(
        device: DeviceId,
        applied: Clock,
        last_observed: Option<(Clock, u32)>,
        latest: Timestamp,
    ) -> Self {
        let (last_observed, last_observed_sequence) = last_observed.unwrap_or_default();
        Self {
            device,
            applied,
            last_observed,
            last_observed_sequence,
            latest,
        }
    }

    pub fn device(&self) -> DeviceId {
        self.device
    }

    /// Every operation this author knows to be applied on its device.
    pub fn applied(&self) -> &Clock {
        &self.applied
    }

    /// Record an operation applied on this device: one received from another
    /// device, or one of this device's own when rebuilding from its log.
    /// Idempotent.
    pub fn observe(&mut self, operation: &Operation) {
        self.applied.observe(operation.id);
        self.latest = self.latest.max(operation.timestamp);
        if operation.author() == self.device
            && operation.id.sequence > self.last_observed_sequence
            && let OperationKind::Observed { clock } = &operation.kind
        {
            self.last_observed = clock.clone();
            self.last_observed_sequence = operation.id.sequence;
        }
    }

    /// Write one operation at wall-clock time `wall`. Returns the operations
    /// to apply, in order: an `Observed` first if this device learned
    /// operations from others since its previous one, then the operation.
    pub fn write(
        &mut self,
        wall: Timestamp,
        kind: OperationKind,
    ) -> Result<Vec<Operation>, WriteError> {
        if self.latest.0 > wall.0.saturating_add(MAX_CLOCK_LEAD_MS) {
            return Err(WriteError::ClockBehind {
                seen: self.latest,
                wall,
            });
        }
        let mut others = self.applied.clone();
        others.remove(self.device);
        let mut written = Vec::with_capacity(2);
        if others != self.last_observed {
            written.push(self.next(wall, OperationKind::Observed { clock: others })?);
        }
        written.push(self.next(wall, kind)?);
        Ok(written)
    }

    fn next(&mut self, wall: Timestamp, kind: OperationKind) -> Result<Operation, WriteError> {
        let sequence = self
            .applied
            .get(self.device)
            .checked_add(1)
            .ok_or(WriteError::SequenceExhausted)?;
        let timestamp = Timestamp(wall.0.max(self.latest.0.saturating_add(1)));
        let operation = Operation {
            id: OpId::new(self.device, sequence),
            timestamp,
            kind,
        };
        self.observe(&operation);
        Ok(operation)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LAPTOP: DeviceId = DeviceId(1);
    const PHONE: DeviceId = DeviceId(2);

    fn tag(name: &str) -> OperationKind {
        OperationKind::RegisterTag { name: name.into() }
    }

    #[test]
    fn timestamps_follow_the_wall_clock_and_never_go_back() {
        let mut author = Author::new(LAPTOP);
        let first = author.write(Timestamp(1000), tag("a")).unwrap();
        assert_eq!(first[0].timestamp, Timestamp(1000));
        // The wall clock went back: the timestamp still increases.
        let second = author.write(Timestamp(900), tag("b")).unwrap();
        assert_eq!(second[0].timestamp, Timestamp(1001));
        assert_eq!(second[0].id, OpId::new(LAPTOP, 2));
    }

    #[test]
    fn an_edit_after_a_sync_is_preceded_by_observed() {
        let mut phone = Author::new(PHONE);
        let from_phone = phone.write(Timestamp(5000), tag("p")).unwrap();

        let mut laptop = Author::new(LAPTOP);
        laptop.write(Timestamp(1000), tag("a")).unwrap();
        laptop.observe(&from_phone[0]);
        let written = laptop.write(Timestamp(2000), tag("b")).unwrap();
        assert_eq!(written.len(), 2);
        let expected: Clock = [(PHONE, 1)].into_iter().collect();
        assert_eq!(written[0].kind, OperationKind::Observed { clock: expected });
        // Above the phone's timestamp, though the laptop's clock is behind.
        assert_eq!(written[0].timestamp, Timestamp(5001));
        assert_eq!(written[1].timestamp, Timestamp(5002));
        // Nothing new learned: no second Observed.
        assert_eq!(laptop.write(Timestamp(6000), tag("c")).unwrap().len(), 1);
    }

    #[test]
    fn a_restored_author_continues_where_it_stopped() {
        let mut phone = Author::new(PHONE);
        let from_phone = phone.write(Timestamp(5000), tag("p")).unwrap();
        let mut laptop = Author::new(LAPTOP);
        laptop.observe(&from_phone[0]);
        let written = laptop.write(Timestamp(6000), tag("a")).unwrap();
        let OperationKind::Observed { clock } = &written[0].kind else {
            panic!("expected an Observed first");
        };

        let mut restored = Author::restore(
            LAPTOP,
            laptop.applied().clone(),
            Some((clock.clone(), written[0].id.sequence)),
            written[1].timestamp,
        );
        // Replaying an older own operation does not move anything back.
        restored.observe(&written[0]);
        let next = restored.write(Timestamp(1000), tag("b")).unwrap();
        assert_eq!(next.len(), 1, "no new Observed: nothing new was learned");
        assert_eq!(next[0].id, OpId::new(LAPTOP, 3));
        assert!(next[0].timestamp > written[1].timestamp);
    }

    #[test]
    fn a_device_refuses_to_write_when_its_clock_is_a_day_behind() {
        let mut phone = Author::new(PHONE);
        let future = phone
            .write(Timestamp(10 * MAX_CLOCK_LEAD_MS), tag("2030"))
            .unwrap();
        let mut laptop = Author::new(LAPTOP);
        laptop.observe(&future[0]);
        assert!(matches!(
            laptop.write(Timestamp(1000), tag("a")),
            Err(WriteError::ClockBehind { .. })
        ));
        // Nothing was written.
        assert_eq!(laptop.applied().get(LAPTOP), 0);
    }
}

use std::collections::BTreeMap;

use super::ids::{DeviceId, OpId};

/// Milliseconds since the Unix epoch, as set by a hybrid clock: the author's
/// wall clock, or one more than the highest timestamp it has seen if that is
/// larger.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct Timestamp(pub u64);

/// Who wrote last, wherever the last writer wins. Compares timestamps first,
/// then device ids, so two different devices never tie.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Version {
    pub timestamp: Timestamp,
    pub device: DeviceId,
}

/// The last sequence seen from each device ("laptop up to 42, phone up to
/// 17"). Logs have no gaps, so this describes a whole set of operations.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Clock {
    // No zero entries: absent means 0.
    last: BTreeMap<DeviceId, u32>,
}

impl Clock {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn get(&self, device: DeviceId) -> u32 {
        self.last.get(&device).copied().unwrap_or(0)
    }

    pub fn contains(&self, id: OpId) -> bool {
        self.get(id.device) >= id.sequence
    }

    /// Raise `device`'s entry to `sequence` (never lowers it).
    pub fn observe(&mut self, id: OpId) {
        if id.sequence > 0 {
            let entry = self.last.entry(id.device).or_insert(0);
            *entry = (*entry).max(id.sequence);
        }
    }

    /// Set `device`'s entry, removing it when `sequence` is 0.
    pub fn set(&mut self, device: DeviceId, sequence: u32) {
        if sequence == 0 {
            self.last.remove(&device);
        } else {
            self.last.insert(device, sequence);
        }
    }

    pub fn remove(&mut self, device: DeviceId) {
        self.last.remove(&device);
    }

    /// Whether every operation in `other` is in `self`.
    pub fn covers(&self, other: &Clock) -> bool {
        other
            .last
            .iter()
            .all(|(device, sequence)| self.get(*device) >= *sequence)
    }

    pub fn merge(&mut self, other: &Clock) {
        for (device, sequence) in &other.last {
            self.observe(OpId::new(*device, *sequence));
        }
    }

    pub fn iter(&self) -> impl Iterator<Item = (DeviceId, u32)> + '_ {
        self.last
            .iter()
            .map(|(device, sequence)| (*device, *sequence))
    }

    pub fn len(&self) -> usize {
        self.last.len()
    }

    pub fn is_empty(&self) -> bool {
        self.last.is_empty()
    }

    /// Number of operations covered.
    pub fn total(&self) -> u64 {
        self.last
            .values()
            .map(|sequence| u64::from(*sequence))
            .sum()
    }
}

impl FromIterator<(DeviceId, u32)> for Clock {
    fn from_iter<I: IntoIterator<Item = (DeviceId, u32)>>(entries: I) -> Self {
        let mut clock = Clock::new();
        for (device, sequence) in entries {
            clock.observe(OpId::new(device, sequence));
        }
        clock
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: DeviceId = DeviceId(1);
    const B: DeviceId = DeviceId(2);

    #[test]
    fn versions_compare_timestamps_then_devices() {
        let early = Version {
            timestamp: Timestamp(10),
            device: B,
        };
        let late = Version {
            timestamp: Timestamp(11),
            device: A,
        };
        let tie = Version {
            timestamp: Timestamp(10),
            device: A,
        };
        assert!(late > early);
        assert!(early > tie);
    }

    #[test]
    fn clocks_cover_and_merge() {
        let small: Clock = [(A, 2)].into_iter().collect();
        let big: Clock = [(A, 3), (B, 1)].into_iter().collect();
        assert!(big.covers(&small));
        assert!(!small.covers(&big));
        let mut merged = small.clone();
        merged.merge(&big);
        assert_eq!(merged, big);
        assert!(big.contains(OpId::new(B, 1)));
        assert!(!big.contains(OpId::new(B, 2)));
        assert_eq!(big.total(), 4);
    }
}

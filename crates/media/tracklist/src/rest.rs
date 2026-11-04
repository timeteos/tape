//! The rest of a list: the tracks still to come, in the order they will
//! play, computed one by one instead of written out. A shuffle is a
//! permutation of indices ([`FeistelPermutation`]), so a list of 100,000
//! tracks is shuffled without being copied.

use std::sync::Arc;

use crate::Track;
use crate::feistel::FeistelPermutation;

#[derive(Debug, Clone)]
pub(crate) struct Rest<T> {
    /// The list.
    tracks: Arc<[T]>,
    /// The tracks this covers: `tracks[first..]`, without `skip`.
    first: usize,
    skip: Option<usize>,
    /// Their order, if shuffled; in order otherwise.
    permutation: Option<FeistelPermutation>,
    /// How many have been taken (written on the tape) already.
    taken: usize,
}

impl<T: Track> Rest<T> {
    /// `tracks[first..]`, in order. `None` if there are none.
    pub(crate) fn in_order(tracks: Arc<[T]>, first: usize) -> Option<Self> {
        Self::new(tracks, first, None, None)
    }

    /// All of `tracks`, shuffled with `seed`.
    pub(crate) fn shuffled(tracks: Arc<[T]>, seed: u64) -> Option<Self> {
        Self::new(tracks, 0, None, Some(seed))
    }

    /// All of `tracks` but `tracks[skip]`, shuffled with `seed`.
    pub(crate) fn shuffled_without(tracks: Arc<[T]>, skip: usize, seed: u64) -> Option<Self> {
        Self::new(tracks, 0, Some(skip), Some(seed))
    }

    fn new(tracks: Arc<[T]>, first: usize, skip: Option<usize>, seed: Option<u64>) -> Option<Self> {
        let mut rest = Self {
            tracks,
            first,
            skip,
            permutation: None,
            taken: 0,
        };
        let count = rest.count();
        if count == 0 {
            return None;
        }
        rest.permutation = seed.map(|seed| FeistelPermutation::new(count, seed));
        Some(rest)
    }

    /// How many tracks this covers, taken or not.
    fn count(&self) -> usize {
        let after_first = self.tracks.len().saturating_sub(self.first);
        let skipped = self
            .skip
            .is_some_and(|skip| skip >= self.first && skip < self.tracks.len());
        after_first - usize::from(skipped)
    }

    /// How many are still to come.
    pub(crate) fn remaining(&self) -> usize {
        self.count() - self.taken
    }

    /// The `index`-th of those still to come.
    pub(crate) fn get(&self, index: usize) -> Option<T> {
        let rank = self.taken.checked_add(index)?;
        if rank >= self.count() {
            return None;
        }
        let rank = self
            .permutation
            .map_or(rank, |permutation| permutation.permute(rank));
        let mut position = self.first + rank;
        if let Some(skip) = self.skip
            && position >= skip
        {
            position += 1;
        }
        Some(self.tracks[position])
    }

    /// The next one, now taken.
    pub(crate) fn take(&mut self) -> Option<T> {
        let track = self.get(0)?;
        self.taken += 1;
        Some(track)
    }

    /// Those still to come, in order.
    pub(crate) fn iter(&self) -> impl Iterator<Item = T> + '_ {
        (0..self.remaining()).map(|index| self.get(index).expect("still to come"))
    }

    /// Whether `track` is still to come.
    pub(crate) fn contains(&self, track: T) -> bool {
        self.iter().any(|candidate| candidate == track)
    }
}

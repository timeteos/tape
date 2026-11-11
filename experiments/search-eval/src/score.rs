//! Ranks, gains and weights.
//!
//! A target's rank is its position in its own section's list. The app shows
//! the first [`SHOWN`] of each section. Several items can carry the very same
//! name (an "Intro" on every album), and a query cannot tell them apart, so
//! the score uses the *adjusted* rank: only hits above the target whose name
//! differs from the target's count.

use crate::library::ItemId;

/// Items the app shows per section.
pub const SHOWN: usize = 5;

/// Gain of a result by adjusted rank (0 based): 1st counts most, nothing past 5th.
pub fn gain(adjusted: Option<usize>) -> f64 {
    match adjusted {
        Some(0) => 1.0,
        Some(1) => 0.7,
        Some(2) => 0.5,
        Some(3) => 0.35,
        Some(4) => 0.25,
        _ => 0.0,
    }
}

/// Gain of an `absent` query: 1 when nothing is shown, otherwise 0.
pub fn absent_gain(shown: usize) -> f64 {
    if shown == 0 { 1.0 } else { 0.0 }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Ranks {
    /// Position of the target in its section.
    pub raw: Option<usize>,
    /// Hits above the target whose name differs from the target's.
    pub adjusted: Option<usize>,
    /// Position in the whole display (artists, albums, tracks, each cut to
    /// [`SHOWN`]); `None` when the target is not displayed.
    pub display: Option<usize>,
}

/// Ranks of `target` in `list`. `key_of` gives the folded name of an item,
/// `offset` how many items the earlier sections display.
pub fn ranks(
    list: &[ItemId],
    target: ItemId,
    target_key: &str,
    key_of: impl Fn(ItemId) -> String,
    offset: usize,
) -> Ranks {
    let Some(raw) = list.iter().position(|id| *id == target) else {
        return Ranks::default();
    };
    let adjusted = list[..raw]
        .iter()
        .filter(|id| key_of(**id) != target_key)
        .count();
    Ranks {
        raw: Some(raw),
        adjusted: Some(adjusted),
        display: (raw < SHOWN).then_some(offset + raw),
    }
}

/// Running weighted mean of gains.
#[derive(Clone, Copy, Debug, Default)]
pub struct Weighted {
    pub weight: f64,
    pub gained: f64,
    pub count: usize,
}

impl Weighted {
    pub fn add(&mut self, weight: f64, gain: f64) {
        self.weight += weight;
        self.gained += weight * gain;
        self.count += 1;
    }

    /// Mean gain, weighted; 0 when empty.
    pub fn mean(&self) -> f64 {
        if self.weight > 0.0 {
            self.gained / self.weight
        } else {
            0.0
        }
    }

    /// Weight lost: what the queries were worth minus what they gained.
    pub fn lost(&self) -> f64 {
        self.weight - self.gained
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gain_table() {
        let g: Vec<f64> = [Some(0), Some(1), Some(2), Some(3), Some(4), Some(5), None]
            .map(gain)
            .to_vec();
        assert_eq!(g, [1.0, 0.7, 0.5, 0.35, 0.25, 0.0, 0.0]);
        assert_eq!(absent_gain(0), 1.0);
        assert_eq!(absent_gain(3), 0.0);
    }

    #[test]
    fn ranks_count_only_differently_named_hits() {
        // Ids 0..=11 are all "intro"; 12 is "other"; the target is 5.
        let key = |id: ItemId| {
            if id < 12 {
                "intro".to_owned()
            } else {
                "other".to_owned()
            }
        };
        let list: Vec<ItemId> = vec![0, 1, 2, 3, 4, 12, 5];
        let r = ranks(&list, 5, "intro", key, 3);
        assert_eq!(r.raw, Some(6));
        assert_eq!(r.adjusted, Some(1));
        assert_eq!(r.display, None);
        let r = ranks(&[12, 0, 5], 5, "intro", key, 3);
        assert_eq!((r.raw, r.adjusted, r.display), (Some(2), Some(1), Some(5)));
        assert_eq!(ranks(&[1, 2], 5, "intro", key, 0), Ranks::default());
    }

    #[test]
    fn weighted_mean_and_loss() {
        let mut w = Weighted::default();
        w.add(10.0, 1.0);
        w.add(2.0, 0.0);
        assert!((w.mean() - 10.0 / 12.0).abs() < 1e-12);
        assert!((w.lost() - 2.0).abs() < 1e-12);
        assert_eq!(Weighted::default().mean(), 0.0);
    }
}

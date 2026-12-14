//! The Elo rating of a track: what the duels the user decided say of it
//! (ADR 0001, `SetTrackField`).

/// A track's rating, and the number of duels that made it. A track that
/// never dueled has none.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Elo {
    pub rating: u16,
    pub duels: u32,
}

/// Which track of a duel the user preferred.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DuelOutcome {
    Left,
    Right,
    /// Neither: both were liked as much.
    Draw,
}

impl Elo {
    /// The rating a track has before its first duel.
    pub const INITIAL_RATING: u16 = 1500;

    /// The rating, [`Self::INITIAL_RATING`] for a track that never dueled.
    pub fn rating_of(elo: Option<Elo>) -> u16 {
        elo.map_or(Self::INITIAL_RATING, |elo| elo.rating)
    }

    /// The duels, 0 for a track that never dueled.
    pub fn duels_of(elo: Option<Elo>) -> u32 {
        elo.map_or(0, |elo| elo.duels)
    }

    /// The ratings of `left` and `right` once the user decided between them.
    /// A track moves fast through its first duels and settles after, as
    /// players do in chess federations.
    pub fn duel(left: Option<Elo>, right: Option<Elo>, outcome: DuelOutcome) -> (Elo, Elo) {
        let score = match outcome {
            DuelOutcome::Left => 1.0,
            DuelOutcome::Right => 0.0,
            DuelOutcome::Draw => 0.5,
        };
        let (left_rating, right_rating) = (Self::rating_of(left), Self::rating_of(right));
        let expected = expected_score(left_rating, right_rating);
        (
            Self::after(left, score - expected),
            Self::after(right, expected - score),
        )
    }

    fn after(elo: Option<Elo>, surprise: f64) -> Elo {
        let duels = Self::duels_of(elo);
        let k = match duels {
            0..10 => 40.0,
            10..30 => 24.0,
            _ => 16.0,
        };
        let rating = f64::from(Self::rating_of(elo)) + k * surprise;
        Elo {
            // `as` saturates: a rating stays within what a `u16` holds.
            rating: rating.round() as u16,
            duels: duels.saturating_add(1),
        }
    }
}

/// How likely the track rated `rating` is to be preferred to the one rated
/// `other`: 0.5 when they are equal, about 0.76 for 200 points more.
pub fn expected_score(rating: u16, other: u16) -> f64 {
    1.0 / (1.0 + 10f64.powf((f64::from(other) - f64::from(rating)) / 400.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_first_duel_moves_both_tracks_by_the_same_amount() {
        let (left, right) = Elo::duel(None, None, DuelOutcome::Left);
        assert_eq!(
            left,
            Elo {
                rating: 1520,
                duels: 1
            }
        );
        assert_eq!(
            right,
            Elo {
                rating: 1480,
                duels: 1
            }
        );
        let (left, right) = Elo::duel(None, None, DuelOutcome::Draw);
        assert_eq!((left.rating, right.rating), (1500, 1500));
        assert_eq!((left.duels, right.duels), (1, 1));
    }

    #[test]
    fn beating_a_weaker_track_gains_less_than_beating_a_stronger_one() {
        let strong = Some(Elo {
            rating: 1700,
            duels: 40,
        });
        let weak = Some(Elo {
            rating: 1300,
            duels: 40,
        });
        let (won_against_weak, _) = Elo::duel(strong, weak, DuelOutcome::Left);
        let (_, won_against_strong) = Elo::duel(strong, weak, DuelOutcome::Right);
        assert!(won_against_weak.rating - 1700 < won_against_strong.rating - 1300);
    }

    #[test]
    fn a_settled_track_moves_less() {
        let settled = Some(Elo {
            rating: 1500,
            duels: 50,
        });
        let (left, right) = Elo::duel(settled, None, DuelOutcome::Right);
        assert_eq!(left.rating, 1492);
        assert_eq!(right.rating, 1520);
    }

    #[test]
    fn expected_scores_are_symmetric() {
        assert_eq!(expected_score(1500, 1500), 0.5);
        let ahead = expected_score(1700, 1500);
        assert!((ahead + expected_score(1500, 1700) - 1.0).abs() < 1e-12);
        assert!((ahead - 0.76).abs() < 0.01);
    }
}

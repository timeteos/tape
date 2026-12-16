//! Online ordinal-probit model for matchup selection. The displayed score
//! remains Elo. See experiments/duel-sampling for the derivation and data.
use std::collections::HashMap;

use tape_catalog::{Catalog, DuelHistory};
use tape_core::{DuelOutcome, TrackId};

use crate::AppResult;

const PAIRS: usize = 64;
/// In units of the prior SD. About 22% draws between random tracks.
const DRAW_MARGIN: f64 = 0.474;

#[derive(Default)]
pub(super) struct Model {
    history: DuelHistory,
    beliefs: HashMap<TrackId, Belief>,
}

pub(super) struct Candidate {
    pub id: TrackId,
    belief: Belief,
}

#[cfg(test)]
impl Candidate {
    pub(super) fn unrated(id: TrackId) -> Self {
        Self {
            id,
            belief: Belief::default(),
        }
    }
}

impl Model {
    /// The tracks a duel may draw, all or only those on this device.
    pub async fn candidates(
        &mut self,
        catalog: &Catalog,
        on_device: bool,
    ) -> AppResult<Vec<Candidate>> {
        for (left, right, outcome) in catalog.read_duels(&mut self.history).await? {
            let a = self.belief(&left);
            let b = self.belief(&right);
            let (a, b) = Comparison::new(a, b).update(outcome);
            self.beliefs.insert(left, a);
            self.beliefs.insert(right, b);
        }
        Ok(catalog
            .duel_candidates(on_device)
            .await?
            .into_iter()
            .map(|id| Candidate {
                belief: self.belief(&id),
                id,
            })
            .collect())
    }

    fn belief(&self, id: &TrackId) -> Belief {
        self.beliefs.get(id).copied().unwrap_or_default()
    }
}

#[derive(Clone, Copy)]
struct Belief {
    mean: f64,
    variance: f64,
}

impl Default for Belief {
    fn default() -> Self {
        Self {
            mean: 0.,
            variance: 1.,
        }
    }
}

fn cdf(z: f64) -> f64 {
    0.5 * libm::erfc(-z * std::f64::consts::FRAC_1_SQRT_2)
}

fn density(z: f64) -> f64 {
    (-0.5 * z * z).exp() / std::f64::consts::TAU.sqrt()
}

/// Population threshold under the standard normal prior. For fewer than
/// 100 tracks the top-100 term applies equally to everyone.
fn threshold(n: usize) -> f64 {
    let fraction = super::RANKING_ROWS as f64 / n as f64;
    if fraction >= 1. {
        return f64::NEG_INFINITY;
    }
    let (mut lo, mut hi) = (-10., 10.);
    for _ in 0..40 {
        let mid = (lo + hi) / 2.;
        if cdf(-mid) > fraction {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    hi
}

impl Belief {
    fn weighted_variance_squared(self, top: f64) -> f64 {
        let above = |cutoff| cdf((self.mean - cutoff) / self.variance.sqrt());
        let weight = 0.01 + 0.1 * above(1.2815515655) + above(top);
        weight * self.variance.powi(2)
    }
}

/// For each outcome, integrals of 1, z and z²−1 over its interval
/// under the standard normal density.
struct Comparison {
    a: Belief,
    b: Belief,
    scale: f64,
    moments: [(f64, f64, f64); 3],
}

impl Comparison {
    fn new(left: Belief, right: Belief) -> Self {
        let scale = (1. + left.variance + right.variance).sqrt();
        let lower = (right.mean - left.mean - DRAW_MARGIN) / scale;
        let upper = (right.mean - left.mean + DRAW_MARGIN) / scale;
        let (l, h) = (density(lower), density(upper));
        let (loss, win) = (cdf(lower), cdf(-upper));
        // Subtract on the small tail to avoid cancellation for unlikely draws.
        let draw = if lower > 0. {
            cdf(-lower) - win
        } else {
            cdf(upper) - loss
        };
        Self {
            a: left,
            b: right,
            scale,
            moments: [
                (loss, -l, -lower * l),
                (draw, l - h, lower * l - upper * h),
                (win, h, upper * h),
            ],
        }
    }

    fn update(&self, outcome: DuelOutcome) -> (Belief, Belief) {
        let (p, first, second) = self.moments[match outcome {
            DuelOutcome::Right => 0,
            DuelOutcome::Draw => 1,
            DuelOutcome::Left => 2,
        }];
        let z = first / p;
        let change = (second / p - z * z) / self.scale.powi(2);
        let posterior = |prior: Belief, sign: f64| Belief {
            mean: prior.mean + sign * prior.variance * z / self.scale,
            variance: prior.variance + prior.variance.powi(2) * change,
        };
        (posterior(self.a, 1.), posterior(self.b, -1.))
    }

    /// The expected reduction in variance equals the variance of the
    /// three possible posterior means. Freeze the importance weights here.
    fn gain(&self, top: f64) -> f64 {
        let info: f64 = self
            .moments
            .iter()
            .map(|(p, first, _)| first * first / p)
            .sum();
        info * (self.a.weighted_variance_squared(top) + self.b.weighted_variance_squared(top))
            / self.scale.powi(2)
    }
}

pub(super) fn pick(
    pool: &[&Candidate],
    library_size: usize,
    random: &mut impl FnMut() -> f64,
) -> Option<(TrackId, TrackId)> {
    if pool.len() < 2 {
        return None;
    }
    let top = threshold(library_size);
    // Ordered pairs give each side equal probability, including on tied gains.
    (0..PAIRS)
        .map(|_| {
            let i = (random() * pool.len() as f64) as usize;
            let j = (random() * (pool.len() - 1) as f64) as usize;
            let (a, b) = (pool[i], pool[j + usize::from(j >= i)]);
            let gain = Comparison::new(a.belief, b.belief).gain(top);
            (gain, a, b)
        })
        .max_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, a, b)| (a.id.clone(), b.id.clone()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn draw_reduces_uncertainty_and_win_moves_both_means() {
        let prior = Belief::default();
        let m = Comparison::new(prior, prior);
        assert!((m.moments[1].0 - 0.216).abs() < 0.001);
        let (a, b) = m.update(DuelOutcome::Draw);
        assert_eq!(a.mean, 0.);
        assert_eq!(a.variance, b.variance);
        assert!(a.variance > 0. && a.variance < prior.variance);
        let (a, b) = m.update(DuelOutcome::Left);
        assert!(a.mean > 0.);
        assert_eq!(a.mean, -b.mean);
        assert_eq!(a.variance, b.variance);
    }

    #[test]
    fn gain_matches_explicit_outcome_average() {
        let a = Belief {
            mean: 1.5,
            variance: 0.25,
        };
        let b = Belief::default();
        let top = threshold(7000);
        assert!((top - 2.18935).abs() < 0.00001);
        let weight = |t: Belief| t.weighted_variance_squared(top) / t.variance.powi(2);
        let m = Comparison::new(a, b);
        let mut expected = 0.;
        for ((p, _, _), outcome) in
            m.moments
                .into_iter()
                .zip([DuelOutcome::Right, DuelOutcome::Draw, DuelOutcome::Left])
        {
            let (x, y) = m.update(outcome);
            expected +=
                p * (weight(a) * (a.variance - x.variance) + weight(b) * (b.variance - y.variance));
        }
        assert!((expected - m.gain(top)).abs() < 1e-12);
        assert!((expected - Comparison::new(b, a).gain(top)).abs() < 1e-12);
    }

    #[test]
    fn picker_selects_the_best_pair_even_when_it_is_first() {
        let leader = |id: &str| Candidate {
            id: TrackId(id.into()),
            belief: Belief {
                mean: 2.,
                variance: 0.6,
            },
        };
        let a = leader("a");
        let b = leader("b");
        let c = Candidate::unrated(TrackId("c".into()));
        // First compare a and b, then a and c for every remaining draw.
        let mut draws = [0., 0.].into_iter().chain([0., 0.75].into_iter().cycle());
        assert_eq!(
            pick(&[&a, &b, &c], 7000, &mut || draws.next().unwrap()),
            Some((a.id, b.id))
        );
    }

    #[test]
    fn favors_potential_leaders_but_moves_on_when_they_are_settled() {
        let top = threshold(7000);
        let new = Belief::default();
        let high = Belief {
            mean: 2.,
            variance: 0.6,
        };
        let settled = Belief {
            variance: 0.01,
            ..high
        };
        let gain = |x, y| Comparison::new(x, y).gain(top);
        assert!(gain(high, high) > gain(new, new));
        assert!(gain(new, new) > gain(settled, settled));
        assert!(gain(high, high) > gain(high, Belief { mean: -2., ..high }));
    }
}

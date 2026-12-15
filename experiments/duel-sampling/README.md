# Choosing duels for a more precise top of the library

Open [report.html](report.html) offline. Compare **true rank** (where the favorites
actually are) with **estimated rank** (where the picker thinks they are). Look at
rating SD alongside error and coverage. A picker can be very confident about a
small group while missing better tracks elsewhere.

Run `./run.sh` here with Bash, g++ (C++20), xargs and Python 3. It replaces the
report and [summary.csv](summary.csv). Defaults are 50 seeds and 12 parallel jobs.
Use `SEEDS=2 JOBS=2 ./run.sh` for a smoke run. The experiment is independent of
the Tape build and never reads the library. Seeds are reproducible with the same
C++ standard library. The included results used GCC 15.3.

## Model

Each library has 7,000 independent standard normal preferences θ. For each seed,
all pickers see the same truth and sequence of noise shocks, with different pairs.
There is no artist information or listening history. The user chooses the left
track when θᵢ − θⱼ + ε exceeds 0.474, the right track below −0.474, and a draw
otherwise. Standard normal noise gives about 21.6% draws for a random pair,
matching the 154/714 snapshot in aggregate. The scale of the noise relative to
taste is an assumption. One draw fraction cannot identify both noise and margin.
The stress scenario uses unit-variance logistic noise and a 50% wider draw band.
The inference model stays unchanged. Draw rates vary with matchup difficulty.

We track two estimates in parallel. Tape's integer Elo steers the original
and focused pickers. For comparable evaluation every policy also uses the same
Gaussian model, initialized with mean 0 and variance 1. Its units are prior
standard deviations. These are **not error bars on Tape's stored Elo**.
The order of tracks tied on a point estimate follows independent synthetic IDs.

For independent Gaussian beliefs with means μ and variances v, let
s² = vᵢ + vⱼ + 1. Standardize the two decision boundaries by subtracting
μᵢ − μⱼ and dividing by s. In each resulting interval o compute the normal
probability pₒ and the integral mₒ of z times the standard normal density.
The new mean for i is μᵢ + (vᵢ/s)mₒ/pₒ, with opposite sign for j. The new
variance is vᵢ + (vᵢ²/s²)(Var[Z | o] − 1). We retain only marginal moments,
dropping correlations after each duel. Repeated comparisons can therefore
produce overconfidence. A draw between equal means leaves both means alone
but carries information about their difference.

## Picking pairs

All policies exclude the last six pairs, without UI prefetch. **Random** draws
two eligible tracks uniformly. **Original** mirrors Tape's fewer-duels and
close-Elo weights. **Focused** adds the working-tree top-100, top-decile and
whole-library mixture with a random depth and all ties at the cutoff.

The two experimental policies score 64 uniformly drawn eligible pairs per turn
and take the best. This bounds cost and limits how often leaders can return.
Neither policy searches all pairs or guarantees a globally optimal sequence.

**Weighted** minimizes expected one-step rating variance with weights frozen
for that decision. The law of total variance gives the score

    gain(i,j) = (wᵢ vᵢ² + wⱼ vⱼ²) / s² × Σₒ mₒ² / pₒ
    wᵢ = 0.01 + 0.1 P(θᵢ > 1.28155) + P(θᵢ > 2.18935)

The thresholds approximate the top 10% and top 100 in the simulated population.
An uncertain track below the cutoff can still have substantial upper-tail mass.
The floor, relative weights and shortlist size are design choices. Real libraries
would require estimating the distribution rather than assuming these thresholds.

**Exponential** minimizes the expected variance of exp(1.5 θ) for both tracks.
This rewards precision progressively more toward the very top. Exponential
tilting shifts the mean of θ by 1.5 v. The posterior expectation of the
transformed score after outcome o equals the prior expectation times the
shifted outcome probability divided by pₒ. The score is the variance of these
conditional expectations across outcomes. Both designs integrate all three
outcomes. Neither directly minimizes rank error.

## Reading the results

The chart groups tracks by true or inferred rank at each checkpoint. Group
widths vary. Rank intervals span the fifth through 95th order statistics of
99 independent posterior library draws. Coverage is the fraction containing
the truth. Check calibration by estimated rank. Conditioning on true extremes
selects observations with unusually large errors even under a correct prior.

In the CSV, hits and elo count true top-100 tracks recovered using Gaussian
means and raw Elo respectively. Decile is percent of the true top 700 recovered.
Order is percent of correctly ordered pairs among the true top 100, ties worth
half. Seen, draws, 95% rating coverage and 90% rank coverage are percentages.
TopSD, topWidth and topError average rating SD, interval span and absolute
rank error over the true top 100. The last three columns compare hits against
Focused with paired, approximate 95% intervals (mean ± 1.96 standard errors).
These describe Monte Carlo variation under the assumptions, not uncertainty
about real user behavior.

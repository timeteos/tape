# How Tape chooses track duels

Tape spends more comparisons on tracks that could be favorites. For each
duel, it samples 64 possible pairs and picks the one expected to reduce
uncertainty the most, giving extra weight to the top 100 and top 10%.

Two numbers answer different questions. **Elo** determines the order shown
in the library. **Preference uncertainty** helps the app decide what to ask
next. It describes a separate estimate of preference in units of the model's
initial standard deviation. It cannot be read as an error bar in Elo points.

Consider two tracks facing each other for the first time, both unrated.

| Decision | Elo after the duel | Estimated preferences | What the picker learns |
| --- | --- | --- | --- |
| Left wins | 1520 and 1480 | +0.566 and −0.566 | The left track is more likely to be a favorite. |
| Draw | 1500 and 1500 | 0 and 0 | Both variances fall from 1 to about 0.675. A repeat is less informative. |

A track that lost once can still have a substantial chance of being a favorite.
There is no minimum Elo, play count or tag requirement.

## What survives a restart

- [tape-core](../core/src/elo.rs) defines the Elo score, duel count and update.
- [tape-catalog](../data/catalog/src/duels.rs) writes both updated scores
  together and reconstructs decisions from the operation log.
- [tape-app](src/ranking/sampling.rs) keeps the preference model in memory for
  the open library. The [ranking module](src/ranking/mod.rs) uses it for both
  immediate and prefetched pairs.

When ranking first opens, the app reads historical Elo changes in local log
order. Later requests read only new changes. The catalog pairs consecutive
writes from the same device, retaining a pending first write across sync
batches. It tries each outcome against the preceding Elo values and accepts
a decision only if it reproduces both stored scores. Concurrent edits can
obscure the original inputs. The reader skips an unmatched pair.

Devices replicate the Elo fields. Each device derives its own sampling model,
so differences in log order or missing decisions can affect future matchups.
Changing the sampling policy requires no new wire field or catalog column.

## Displayed Elo

For ratings $R_i$ and $R_j$, the expected score of the left track is

$$
E_i = \frac{1}{1+10^{(R_j-R_i)/400}}.
$$

The observed score $S_i$ is 1 for a win, 0.5 for a draw and 0 for a loss.
The right track uses the complementary scores. Each track starts at 1500
and updates independently with its own step size.

$$
R_i' = \operatorname{round}\bigl(R_i + K_i(S_i-E_i)\bigr)
$$

For 0–9 prior duels, $K_i=40$. For 10–29 it is 24, then 16 thereafter.
The leaderboard includes rated tracks only. Equal ratings sort by fewer
duels first, then track ID.

## Learning preference and uncertainty

The picker starts each track with an independent Gaussian belief
$\theta_i \sim \mathcal N(\mu_i,v_i)$, initially $\mu_i=0$ and $v_i=1$.
Here $v_i$ is the **variance**. The standard deviation is $\sqrt{v_i}$.

The model assumes a noisy preference difference

$$
D = \theta_i-\theta_j+\epsilon, \qquad \epsilon\sim\mathcal N(0,1).
$$

The left track wins above $d=0.474$, the right wins below $-d$, and the
interval between them gives a draw. This margin predicts about 21.6% draws
for two fresh tracks. The draw rate can change as the picker selects pairs.

Before observing the result, $D$ has mean $\mu_i-\mu_j$ and variance
$s^2=1+v_i+v_j$. Standardize each outcome's interval by subtracting that
mean and dividing by $s$. For an interval $(a,b)$, let $\Phi$ and $\phi$
be the standard normal CDF and density. Define

$$
p_o=\Phi(b)-\Phi(a),\quad m_o=\phi(a)-\phi(b),\quad
h_o=a\phi(a)-b\phi(b).
$$

At infinite endpoints the density and its product with the endpoint tend
to zero. After observing outcome $o$, set $z=m_o/p_o$. The update is

$$
\mu_i'=\mu_i+\frac{v_i}{s}z,\qquad
v_i'=v_i+\frac{v_i^2}{s^2}\left(\frac{h_o}{p_o}-z^2\right).
$$

The right track uses its own variance and subtracts the mean adjustment.
Both updates use the same pre-duel beliefs. The app keeps only the two
marginal means and variances. Discarding correlations between tracks can
make the model overconfident, especially after repeated comparisons.

## Choosing the next pair

For a library of $N$ tracks, the picker uses fixed population thresholds
from the initial standard normal distribution. The top-decile threshold is
$\Phi^{-1}(0.9)$. The top-100 threshold is $\Phi^{-1}(1-100/N)$ when
$N>100$. In smaller libraries every track qualifies for the top-100 term.

For each threshold $t$, compute the chance of exceeding it under the track's
current belief, $P_i(t)=\Phi((\mu_i-t)/\sqrt{v_i})$. The weight is

$$
w_i=0.01+0.1P_i(t_{10\%})+P_i(t_{100}).
$$

These probabilities approximate membership in the top groups. Actual rank
depends on all other tracks. The floor keeps every track relevant, and the
two bonuses intentionally overlap. The weights and shortlist size are
design choices.

For each eligible pair, hold its weights fixed and average over left win,
draw and right win. The law of total variance gives the same gain without
performing three trial updates.

$$
G(i,j)=\sum_{k\in\{i,j\}}w_k\left(v_k-\sum_o p_o v'_{k,o}\right)
=\frac{w_i v_i^2+w_j v_j^2}{s^2}\sum_o\frac{m_o^2}{p_o}.
$$

Tape samples ordered pairs uniformly, with distinct tracks in each pair.
It takes the highest gain among the 64 draws. This optimizes the next
comparison within that sample. It cannot guarantee the best sequence of
duels or the smallest eventual rank error.

The last six duels sit out when at least two fresh tracks remain. Otherwise
the immediate picker uses the whole library. Prefetching reserves up to two
disjoint pairs and stops when too few fresh tracks remain. A prefetched
pair can therefore reflect beliefs from before the latest decision.

## Evaluating the policy

The [simulation](../../experiments/duel-sampling/README.md) compares pickers
on synthetic libraries with known preferences. In the
[interactive report](../../experiments/duel-sampling/report.html), compare
uncertainty by **estimated rank** with error by **true rank**. A picker
can become confident about its current leaders while missing better tracks.
Check top-100 recovery and ordering within the true top 100 separately.

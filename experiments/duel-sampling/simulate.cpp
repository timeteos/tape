// Standalone paired Monte Carlo experiment. See README.md for the model.
#include <algorithm>
#include <array>
#include <cassert>
#include <cmath>
#include <deque>
#include <iostream>
#include <numeric>
#include <random>
#include <string>
#include <vector>

using namespace std;
constexpr int N = 7000;
constexpr double noise = 1.0;    // SD of the noise in a performance difference
constexpr double margin = 0.474; // ~154/714 draws for random pairs
constexpr double tilt = 1.5;
using Pair = pair<int, int>;
using Triple = array<double, 3>;
using RNG = mt19937_64;
double uniform(RNG &rng) { return generate_canonical<double, 53>(rng); }
double cdf(double x) { return 0.5 * erfc(-x / sqrt(2.)); }
double pdf(double x) { return exp(-0.5 * x * x) / sqrt(2 * M_PI); }

struct Track {
    double mu = 0, v = 1;
    int elo = 1500, n = 0;
    bool recent = false;
    double weight() const { return 1. / (1 + n); }
};

struct Match {
    double s, a, b;
    Triple p, first, second;
    Match(const Track &x, const Track &y) {
        s = sqrt(x.v + y.v + noise * noise);
        a = (y.mu - x.mu - margin) / s;
        b = a + 2 * margin / s;
        p = probabilities(0);
        double l = pdf(a), h = pdf(b);
        // Unnormalized integrals of z and z^2-1 against the standard normal.
        first = {-l, l - h, h};
        second = {-a * l, a * l - b * h, b * h};
    }
    Triple probabilities(double shift) const {
        double left = cdf(a - shift), right = cdf(shift - b);
        return {left, 1 - left - right, right};
    }
    void update(Track &x, Track &y, int outcome) const {
        double z = first[outcome] / p[outcome];
        double change = (second[outcome] / p[outcome] - z * z) / (s * s);
        x.mu += x.v * z / s;
        y.mu -= y.v * z / s;
        x.v += x.v * x.v * change;
        y.v += y.v * y.v * change;
        assert(x.v > 0 && y.v > 0);
    }
    // Expected reduction in variance of exp(tilt * true rating).
    // Exponential tilting shifts the latent Gaussian mean by tilt*v.
    double utility_gain(const Track &t, int sign) const {
        auto shifted = probabilities(sign * tilt * t.v / s);
        double gain = 0;
        for (int k = 0; k < 3; ++k)
            gain += pow(shifted[k] - p[k], 2) / p[k];
        return exp(2 * tilt * t.mu + tilt * tilt * t.v) * gain;
    }
    double weighted_gain(const Track &x, const Track &y) const {
        double info = 0;
        for (int k = 0; k < 3; ++k)
            info += first[k] * first[k] / p[k];
        auto weight = [](const Track &t) {
            // Expected population percentile weights, frozen for this duel.
            double sd = sqrt(t.v);
            return t.v * t.v * (.01 + .1 * cdf((t.mu - 1.28155) / sd) + cdf((t.mu - 2.18935) / sd));
        };
        return (weight(x) + weight(y)) * info / (s * s);
    }
};

void elo_update(Track &x, Track &y, int outcome) {
    double delta = outcome * .5 - 1 / (1 + pow(10., (y.elo - x.elo) / 400.));
    auto k = [](int n) { return n < 10 ? 40 : n < 30 ? 24 : 16; };
    x.elo = round(x.elo + k(x.n) * delta);
    y.elo = round(y.elo - k(y.n) * delta);
    ++x.n;
    ++y.n;
}

using Library = vector<Track>;
template <class Weight> int sample(const vector<int> &pool, RNG &rng, Weight weight) {
    vector<double> sums;
    sums.reserve(pool.size());
    double total = 0;
    for (int i : pool)
        sums.push_back(total += weight(i));
    return pool[upper_bound(sums.begin(), sums.end(), uniform(rng) * total) - sums.begin()];
}

// Mirrors Tape's pre-change ("discovery") and working-tree ("focused") pickers.
Pair tape(const Library &lib, RNG &rng, bool focused) {
    double mode = focused ? uniform(rng) : 0;
    vector<int> pool;
    pool.reserve(N);
    if (mode >= 1. / 3) {
        for (int i = 0; i < N; ++i)
            if (!lib[i].recent && lib[i].n)
                pool.push_back(i);
        int n = pool.size();
        int limit = mode < 2. / 3 ? min(100, (n + 3) / 4) : (n + 9) / 10;
        if (limit >= 2) {
            int rank = 1 + int(uniform(rng) * (limit - 1));
            nth_element(pool.begin(), pool.begin() + rank, pool.end(),
                        [&](int a, int b) { return lib[a].elo > lib[b].elo; });
            int threshold = lib[pool[rank]].elo;
            erase_if(pool, [&](int i) { return lib[i].elo < threshold; });
        }
        if (int(pool.size()) == n)
            pool.clear();
    }
    if (pool.empty())
        for (int i = 0; i < N; ++i)
            if (!lib[i].recent)
                pool.push_back(i);
    int i = sample(pool, rng, [&](int a) { return lib[a].weight(); });
    int j = sample(pool, rng, [&](int b) {
        double gap = (lib[b].elo - lib[i].elo) / 150.;
        return i == b ? 0. : (exp(-gap * gap) + .02) * sqrt(lib[b].weight());
    });
    return {i, j};
}

Pair choose(const Library &lib, RNG &rng, const string &policy) {
    if (policy == "focused" || policy == "discovery")
        return tape(lib, rng, policy == "focused");
    auto fresh = [&](int skip) {
        int i;
        do
            i = int(uniform(rng) * N);
        while (lib[i].recent || i == skip);
        return i;
    };
    double best = -1;
    Pair pair;
    for (int k = 0; k < 64; ++k) {
        int i = fresh(-1), j = fresh(i);
        if (policy == "uniform")
            return {i, j};
        const auto &x = lib[i], &y = lib[j];
        Match m(x, y);
        double gain = policy == "weighted" ? m.weighted_gain(x, y)
                                           : m.utility_gain(x, 1) + m.utility_gain(y, -1);
        if (gain > best) {
            best = gain;
            pair = {i, j};
        }
    }
    return pair;
}

template <class Value> vector<int> ranks(Value value) {
    vector<int> order(N), rank(N);
    iota(order.begin(), order.end(), 0);
    // IDs are independent of truth, so ties are broken independently too.
    sort(order.begin(), order.end(),
         [&](int i, int j) { return value(i) == value(j) ? i < j : value(i) > value(j); });
    for (int i = 0; i < N; ++i)
        rank[order[i]] = i + 1;
    return rank;
}

struct Stats {
    int n = 0, seen = 0, covers = 0, rank_covers = 0, top100 = 0, top700 = 0, elo100 = 0;
    double sd = 0, squared = 0, width = 0, error = 0, duels = 0;
};

void report(const Library &lib, const vector<double> &truth, int seed, string policy, int step,
            int draws, string scenario) {
    auto actual = ranks([&](int i) { return truth[i]; });
    auto estimate = ranks([&](int i) { return lib[i].mu; });
    auto elo = ranks([&](int i) { return lib[i].elo; });
    vector<int> top;
    for (int i = 0; i < N; ++i)
        if (actual[i] <= 100)
            top.push_back(i);
    double correct = 0;
    for (int i : top)
        for (int j : top)
            if (actual[i] < actual[j])
                correct += lib[i].mu == lib[j].mu ? 0.5 : lib[i].mu > lib[j].mu;
    RNG rng(50000 + seed);
    normal_distribution<double> normal;
    vector<array<int, 99>> samples(N);
    vector<double> scores(N);
    for (int k = 0; k < 99; ++k) {
        for (int i = 0; i < N; ++i)
            scores[i] = lib[i].mu + sqrt(lib[i].v) * normal(rng);
        auto rank = ranks([&](int i) { return scores[i]; });
        for (int i = 0; i < N; ++i)
            samples[i][k] = rank[i];
    }
    constexpr int ends[] = {10, 50, 100, 350, 700, 1400, 2800, 4200, 5600, 6300, 7000};
    Stats stats[2][size(ends)]{};
    for (int i = 0; i < N; ++i) {
        auto &r = samples[i];
        sort(r.begin(), r.end());
        auto t = lib[i];
        double err = t.mu - truth[i];
        for (int axis : {0, 1}) {
            int rank = axis ? estimate[i] : actual[i];
            auto &s = stats[axis][lower_bound(begin(ends), end(ends), rank) - begin(ends)];
            ++s.n;
            s.seen += t.n > 0;
            s.duels += t.n;
            s.sd += sqrt(t.v);
            s.squared += err * err;
            s.covers += abs(err) <= 1.959964 * sqrt(t.v);
            s.rank_covers += r[4] <= actual[i] && actual[i] <= r[94];
            s.width += r[94] - r[4];
            s.error += abs(estimate[i] - actual[i]);
            s.top100 += actual[i] <= 100 && estimate[i] <= 100;
            s.top700 += actual[i] <= 700 && estimate[i] <= 700;
            s.elo100 += actual[i] <= 100 && elo[i] <= 100;
        }
    }
    for (int axis : {0, 1})
        for (size_t k = 0; k < size(ends); ++k) {
            auto s = stats[axis][k];
            cout << scenario << ',' << seed << ',' << policy << ',' << step << ',' << draws << ','
                 << (axis ? "estimated" : "true") << ',' << ends[k] << ',' << s.n << ',' << s.seen
                 << ',' << s.duels << ',' << s.sd << ',' << s.squared << ',' << s.covers << ','
                 << s.width << ',' << s.rank_covers << ',' << s.error << ',' << s.top100 << ','
                 << s.top700 << ',' << s.elo100 << ',' << correct / 49.5 << '\n';
        }
}

int main(int argc, char **argv) {
    if (argc != 3)
        return 1;
    int seed = stoi(argv[1]);
    string scenario = argv[2];
    assert(scenario == "base" || scenario == "stress");
    RNG world(seed);
    normal_distribution<double> normal;
    vector<double> truth(N), shocks(10000);
    for (auto &x : truth)
        x = normal(world);
    for (auto &z : shocks) {
        if (scenario == "base")
            z = normal(world);
        else {
            double u = uniform(world);
            z = log(u / (1 - u)) * sqrt(3.) / M_PI;
        }
    }
    double band = scenario == "base" ? margin : margin * 1.5;
    for (string policy : {"uniform", "discovery", "focused", "weighted", "utility"}) {
        Library lib(N);
        RNG rng(10000 + seed);
        deque<int> recent;
        int draws = 0;
        for (int step = 1; step <= 10000; ++step) {
            auto [i, j] = choose(lib, rng, policy);
            assert(i != j && !lib[i].recent && !lib[j].recent);
            double diff = truth[i] - truth[j] + noise * shocks[step - 1];
            int outcome = diff < -band ? 0 : diff > band ? 2 : 1;
            draws += outcome == 1;
            Match(lib[i], lib[j]).update(lib[i], lib[j], outcome);
            elo_update(lib[i], lib[j], outcome);
            for (int id : {i, j}) {
                lib[id].recent = true;
                recent.push_back(id);
                if (recent.size() > 12) {
                    lib[recent.front()].recent = false;
                    recent.pop_front();
                }
            }
            if (step == 100 || step == 500 || step == 1000 || step == 5000 || step == 10000)
                report(lib, truth, seed, policy, step, draws, scenario);
        }
    }
}

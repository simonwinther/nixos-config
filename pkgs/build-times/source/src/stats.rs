//! Descriptive and robust statistics over rebuild durations.
//!
//! Durations are right-skewed: most rebuilds reuse the store and finish in
//! seconds, while a changed toolchain takes many minutes. Outliers, trends,
//! level shifts and comparisons are therefore judged on a log scale, where a
//! doubling counts the same at any size, and summaries report percentiles
//! rather than relying on the mean.

use std::collections::VecDeque;

/// Summary of a set of durations in seconds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Summary {
    pub count: usize,
    pub sum: f64,
    pub mean: f64,
    pub stddev: f64,
    pub min: f64,
    pub p05: f64,
    pub p25: f64,
    pub p50: f64,
    pub p75: f64,
    pub p90: f64,
    pub p95: f64,
    pub max: f64,
}

impl Summary {
    /// Summarizes values that are already sorted ascending.
    pub fn of_sorted(sorted: &[f64]) -> Option<Self> {
        let count = sorted.len();
        if count == 0 {
            return None;
        }
        let sum: f64 = sorted.iter().sum();
        let mean = sum / count as f64;
        let variance = if count > 1 {
            sorted.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / (count - 1) as f64
        } else {
            0.0
        };
        Some(Self {
            count,
            sum,
            mean,
            stddev: variance.sqrt(),
            min: sorted[0],
            p05: percentile(sorted, 0.05),
            p25: percentile(sorted, 0.25),
            p50: percentile(sorted, 0.50),
            p75: percentile(sorted, 0.75),
            p90: percentile(sorted, 0.90),
            p95: percentile(sorted, 0.95),
            max: sorted[count - 1],
        })
    }

    pub fn of(values: impl IntoIterator<Item = f64>) -> Option<Self> {
        Self::of_sorted(&sorted(values))
    }
}

pub fn sorted(values: impl IntoIterator<Item = f64>) -> Vec<f64> {
    let mut values: Vec<f64> = values.into_iter().filter(|v| v.is_finite()).collect();
    values.sort_unstable_by(f64::total_cmp);
    values
}

/// Linearly interpolated percentile (`q` in 0..=1) of sorted values, matching
/// the default of NumPy and R (type 7).
pub fn percentile(sorted: &[f64], q: f64) -> f64 {
    match sorted.len() {
        0 => f64::NAN,
        1 => sorted[0],
        n => {
            let rank = q.clamp(0.0, 1.0) * (n - 1) as f64;
            let low = rank.floor() as usize;
            let high = rank.ceil() as usize;
            sorted[low] + (sorted[high] - sorted[low]) * (rank - low as f64)
        }
    }
}

/// Median in linear time; reorders `values`.
pub fn median_unsorted(values: &mut [f64]) -> f64 {
    let n = values.len();
    if n == 0 {
        return f64::NAN;
    }
    let (_, upper, _) = values.select_nth_unstable_by(n / 2, f64::total_cmp);
    let upper = *upper;
    if !n.is_multiple_of(2) {
        return upper;
    }
    let lower = values[..n / 2]
        .iter()
        .copied()
        .fold(f64::NEG_INFINITY, f64::max);
    (lower + upper) / 2.0
}

/// Share of values below `value`, counting ties as half (mid-rank), in 0..=1.
pub fn percentile_rank(sorted: &[f64], value: f64) -> f64 {
    if sorted.is_empty() {
        return f64::NAN;
    }
    let below = sorted.partition_point(|v| *v < value);
    let through = sorted.partition_point(|v| *v <= value);
    (below as f64 + (through - below) as f64 / 2.0) / sorted.len() as f64
}

/// A distribution-free 95% confidence interval for the median, from the
/// order statistics whose ranks bound the Binomial(n, ½) distribution.
/// Fewer than six values cannot reach 95% coverage.
pub fn median_ci95(sorted: &[f64]) -> Option<(f64, f64)> {
    let n = sorted.len();
    if n < 6 {
        return None;
    }
    // Values excluded from each end; the interval is sorted[k]..=sorted[n-1-k].
    let excluded = if n <= 1000 {
        // The largest k with 2·P(B ≤ k) ≤ 5%; P(B = 0) = ½ⁿ does not
        // underflow for n up to 1000.
        let mut mass = 0.5f64.powi(n as i32);
        let mut cumulative = mass;
        let mut k = 0usize;
        loop {
            let next = mass * (n - k) as f64 / (k + 1) as f64;
            if 2.0 * (cumulative + next) > 0.05 {
                break k;
            }
            mass = next;
            cumulative += next;
            k += 1;
        }
    } else {
        // Normal approximation with continuity correction.
        let n = n as f64;
        (n / 2.0 - 0.5 - 1.959_964 * n.sqrt() / 2.0)
            .floor()
            .max(0.0) as usize
    };
    Some((sorted[excluded], sorted[n - 1 - excluded]))
}

/// Trailing mean of the last `window` present values at each position; gaps
/// stay gaps so activations missing from a build do not drag the mean to zero.
pub fn rolling_mean(values: &[Option<f64>], window: usize) -> Vec<Option<f64>> {
    let mut out = Vec::with_capacity(values.len());
    if window == 0 {
        out.resize(values.len(), None);
        return out;
    }
    let mut recent = VecDeque::with_capacity(window);
    let mut sum = 0.0;
    for value in values {
        match value {
            Some(v) => {
                if recent.len() == window {
                    sum -= recent.pop_front().unwrap_or(0.0);
                }
                recent.push_back(*v);
                sum += v;
                out.push(Some(sum / recent.len() as f64));
            }
            None => out.push(None),
        }
    }
    out
}

/// Trailing median of the last `window` present values, which a single slow
/// rebuild cannot pull upwards the way it pulls a mean.
pub fn rolling_median(values: &[Option<f64>], window: usize) -> Vec<Option<f64>> {
    let mut out = Vec::with_capacity(values.len());
    if window == 0 {
        out.resize(values.len(), None);
        return out;
    }
    let mut recent: VecDeque<f64> = VecDeque::with_capacity(window);
    // The same values kept sorted; windows are small, so insertion is cheap.
    let mut ordered: Vec<f64> = Vec::with_capacity(window);
    for value in values {
        let Some(v) = *value else {
            out.push(None);
            continue;
        };
        if recent.len() == window
            && let Some(old) = recent.pop_front()
        {
            let at = ordered.partition_point(|x| x.total_cmp(&old).is_lt());
            ordered.remove(at);
        }
        recent.push_back(v);
        let at = ordered.partition_point(|x| x.total_cmp(&v).is_lt());
        ordered.insert(at, v);
        out.push(Some(percentile(&ordered, 0.5)));
    }
    out
}

/// Duration on the scale outliers, trends and comparisons are judged on.
pub fn log_scale(seconds: f64) -> f64 {
    seconds.max(0.0).ln_1p()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    Slow,
    Fast,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Outlier {
    pub direction: Direction,
    /// Modified z-score (Iglewicz and Hoaglin) on the log scale.
    pub score: f64,
}

/// Robust location and spread used to score individual durations.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spread {
    median: f64,
    scale: f64,
}

/// Values beyond this modified z-score are flagged (Iglewicz and Hoaglin).
pub const OUTLIER_SCORE: f64 = 3.5;
/// Fewer values than this cannot establish what is typical.
pub const OUTLIER_MIN_SAMPLES: usize = 6;

impl Spread {
    pub fn of(values: impl IntoIterator<Item = f64>) -> Option<Self> {
        Self::of_sorted(&sorted(values))
    }

    /// From durations sorted ascending; the log scale keeps them sorted.
    pub fn of_sorted(sorted: &[f64]) -> Option<Self> {
        if sorted.len() < OUTLIER_MIN_SAMPLES {
            return None;
        }
        let logs: Vec<f64> = sorted.iter().map(|v| log_scale(*v)).collect();
        let median = percentile(&logs, 0.5);
        let mut deviations: Vec<f64> = logs.iter().map(|v| (v - median).abs()).collect();
        let mad = median_unsorted(&mut deviations);
        // With over half the values identical the MAD is zero; the mean
        // absolute deviation, scaled to match, still separates the rest.
        let scale = if mad > 0.0 {
            mad / 0.6745
        } else {
            1.253_314 * deviations.iter().sum::<f64>() / deviations.len() as f64
        };
        (scale > 0.0).then_some(Self { median, scale })
    }

    pub fn score(&self, seconds: f64) -> f64 {
        (log_scale(seconds) - self.median) / self.scale
    }

    pub fn classify(&self, seconds: f64) -> Option<Outlier> {
        let score = self.score(seconds);
        (score.abs() > OUTLIER_SCORE).then_some(Outlier {
            direction: if score > 0.0 {
                Direction::Slow
            } else {
                Direction::Fast
            },
            score,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Trend {
    /// Relative change in a typical duration over 30 days (0.1 = 10% slower).
    pub per_30_days: f64,
    pub samples: usize,
}

/// Points beyond this are thinned evenly so pairwise slopes stay cheap.
const PAIRWISE_MAX_POINTS: usize = 800;
const SECONDS_PER_DAY: f64 = 86_400.0;
/// A monthly rate is only reported from at least a month of rebuilds.
pub const TREND_MIN_DAYS: i64 = 30;
pub const TREND_MIN_SAMPLES: usize = 8;

/// Every `stride`-th item, so that at most `limit` remain.
fn thinned<T: Copy>(items: &[T], limit: usize) -> Vec<T> {
    let stride = items.len().div_ceil(limit.max(1)).max(1);
    items.iter().step_by(stride).copied().collect()
}

/// Theil–Sen slope: the median of all pairwise slopes, which a few unusual
/// points cannot swing. Large inputs are thinned evenly.
pub fn theil_sen(points: &[(f64, f64)]) -> Option<f64> {
    let points = thinned(points, PAIRWISE_MAX_POINTS);
    let mut slopes = Vec::with_capacity(points.len() * points.len().saturating_sub(1) / 2);
    for (i, a) in points.iter().enumerate() {
        for b in &points[i + 1..] {
            let dx = b.0 - a.0;
            if dx.abs() > 1e-9 {
                slopes.push((b.1 - a.1) / dx);
            }
        }
    }
    (!slopes.is_empty()).then(|| median_unsorted(&mut slopes))
}

/// Theil–Sen slope of log durations over time, as a monthly relative change.
pub fn trend(points: &[(i64, f64)]) -> Option<Trend> {
    if points.len() < TREND_MIN_SAMPLES {
        return None;
    }
    let span = points.iter().map(|p| p.0).max()? - points.iter().map(|p| p.0).min()?;
    if span < TREND_MIN_DAYS * 86_400 {
        return None;
    }
    let scaled: Vec<(f64, f64)> = points
        .iter()
        .map(|&(t, v)| (t as f64 / SECONDS_PER_DAY, log_scale(v)))
        .collect();
    let slope = theil_sen(&scaled)?;
    Some(Trend {
        per_30_days: (slope * 30.0).exp() - 1.0,
        samples: scaled.len().min(PAIRWISE_MAX_POINTS),
    })
}

/// Relative change of the median of the latest `window` values against the
/// `window` before them.
pub fn recent_change(values: &[f64], window: usize) -> Option<(f64, usize)> {
    let window = window.min(values.len() / 2);
    if window < 2 {
        return None;
    }
    let recent = sorted(values[values.len() - window..].iter().copied());
    let before = sorted(
        values[values.len() - 2 * window..values.len() - window]
            .iter()
            .copied(),
    );
    let (recent, before) = (percentile(&recent, 0.5), percentile(&before, 0.5));
    (before > 0.0).then(|| (recent / before - 1.0, window))
}

/// A stretch of rebuilds with a stable typical duration.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Level {
    /// Half-open range of indices into the values given to [`levels`].
    pub start: usize,
    pub end: usize,
    pub median: f64,
}

/// Levels never hold fewer rebuilds than this, so one odd run is not a shift.
pub const LEVEL_MIN_RUNS: usize = 5;
const LEVEL_MAX_COUNT: usize = 8;
/// Penalty per added shift, in units of the noise variance (about 2·ln n
/// would be the Schwarz criterion; durations are noisier than Gaussian).
const LEVEL_PENALTY: f64 = 3.0;
/// Rebuild durations always vary by around 10%; smoother series would
/// otherwise have every gentle drift split into levels.
const LEVEL_MIN_NOISE: f64 = 0.1;

/// Splits durations into stretches whose typical value differs, by binary
/// segmentation of log durations. Single extreme runs are clipped first so
/// they cannot form a level of their own, and the noise level is taken from
/// successive differences so the shifts themselves do not inflate it.
pub fn levels(values: &[f64]) -> Vec<Level> {
    let n = values.len();
    if n == 0 {
        return Vec::new();
    }
    let median_of = |range: &[f64]| median_unsorted(&mut range.to_vec());
    let whole = || {
        let median = median_of(values);
        vec![Level {
            start: 0,
            end: n,
            median,
        }]
    };
    if n < 2 * LEVEL_MIN_RUNS {
        return whole();
    }
    let logs: Vec<f64> = values.iter().map(|v| log_scale(*v)).collect();
    let center = median_unsorted(&mut logs.clone());
    let mut deviations: Vec<f64> = logs.iter().map(|v| (v - center).abs()).collect();
    let mad = median_unsorted(&mut deviations) * 1.4826;
    let clipped: Vec<f64> = if mad > 0.0 {
        logs.iter()
            .map(|v| v.clamp(center - 3.0 * mad, center + 3.0 * mad))
            .collect()
    } else {
        logs
    };
    let mut steps: Vec<f64> = clipped.windows(2).map(|w| (w[1] - w[0]).abs()).collect();
    let sigma =
        (median_unsorted(&mut steps) * 1.4826 / std::f64::consts::SQRT_2).max(LEVEL_MIN_NOISE);
    let mut prefix = Vec::with_capacity(n + 1);
    prefix.push(0.0);
    for v in &clipped {
        prefix.push(prefix.last().copied().unwrap_or(0.0) + v);
    }
    let threshold = LEVEL_PENALTY * (n as f64).ln() * sigma * sigma;
    let mut cuts = vec![0, n];
    let mut pending = vec![(0, n)];
    while let Some((low, high)) = pending.pop() {
        if cuts.len() > LEVEL_MAX_COUNT {
            break;
        }
        let total = prefix[high] - prefix[low];
        let count = (high - low) as f64;
        let best = (low + LEVEL_MIN_RUNS..=high.saturating_sub(LEVEL_MIN_RUNS))
            .map(|cut| {
                let left = (cut - low) as f64;
                let right = count - left;
                let left_mean = (prefix[cut] - prefix[low]) / left;
                let right_mean = (total - (prefix[cut] - prefix[low])) / right;
                // Reduction in squared error from splitting at `cut`.
                (cut, left * right / count * (left_mean - right_mean).powi(2))
            })
            .max_by(|a, b| a.1.total_cmp(&b.1));
        if let Some((cut, gain)) = best
            && gain > threshold
        {
            cuts.push(cut);
            pending.push((low, cut));
            pending.push((cut, high));
        }
    }
    cuts.sort_unstable();
    cuts.windows(2)
        .map(|w| Level {
            start: w[0],
            end: w[1],
            median: median_of(&values[w[0]..w[1]]),
        })
        .collect()
}

/// Mid-ranks (ties share the average rank), one-based.
pub fn ranks(values: &[f64]) -> Vec<f64> {
    let mut order: Vec<usize> = (0..values.len()).collect();
    order.sort_by(|&a, &b| values[a].total_cmp(&values[b]));
    let mut out = vec![0.0; values.len()];
    let mut i = 0;
    while i < order.len() {
        let mut j = i;
        while j + 1 < order.len() && values[order[j + 1]] == values[order[i]] {
            j += 1;
        }
        let rank = (i + j) as f64 / 2.0 + 1.0;
        for &index in &order[i..=j] {
            out[index] = rank;
        }
        i = j + 1;
    }
    out
}

fn pearson(x: &[f64], y: &[f64]) -> Option<f64> {
    let n = x.len() as f64;
    let (mx, my) = (x.iter().sum::<f64>() / n, y.iter().sum::<f64>() / n);
    let (mut sxy, mut sxx, mut syy) = (0.0, 0.0, 0.0);
    for (a, b) in x.iter().zip(y) {
        sxy += (a - mx) * (b - my);
        sxx += (a - mx).powi(2);
        syy += (b - my).powi(2);
    }
    (sxx > 0.0 && syy > 0.0).then(|| sxy / (sxx * syy).sqrt())
}

/// Spearman's rank correlation: how consistently `y` rises with `x`,
/// whatever the shape of the relation.
pub fn spearman(x: &[f64], y: &[f64]) -> Option<f64> {
    if x.len() != y.len() || x.len() < 3 {
        return None;
    }
    pearson(&ranks(x), &ranks(y))
}

/// The complementary error function (Numerical Recipes `erfcc`, relative
/// error below 1.2e-7), for normal tail probabilities.
fn erfc(x: f64) -> f64 {
    let z = x.abs();
    let t = 1.0 / (1.0 + 0.5 * z);
    let poly = -z * z - 1.265_512_23
        + t * (1.000_023_68
            + t * (0.374_091_96
                + t * (0.096_784_18
                    + t * (-0.186_288_06
                        + t * (0.278_868_07
                            + t * (-1.135_203_98
                                + t * (1.488_515_87 + t * (-0.822_152_23 + t * 0.170_872_77))))))));
    let r = t * poly.exp();
    if x >= 0.0 { r } else { 2.0 - r }
}

/// Mann–Whitney U test of whether one group's durations tend to be larger.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RankTest {
    /// Two-sided p-value from the normal approximation with tie correction.
    pub p: f64,
    /// The probability that a run from the second group is slower than one
    /// from the first, ties counting half (the common-language effect size).
    pub superiority: f64,
}

pub fn mann_whitney(a: &[f64], b: &[f64]) -> Option<RankTest> {
    let (na, nb) = (a.len(), b.len());
    if na < 2 || nb < 2 {
        return None;
    }
    let mut all: Vec<(f64, bool)> = a
        .iter()
        .map(|v| (*v, false))
        .chain(b.iter().map(|v| (*v, true)))
        .collect();
    all.sort_by(|x, y| x.0.total_cmp(&y.0));
    let n = all.len();
    let (mut rank_sum_b, mut ties) = (0.0, 0.0);
    let mut i = 0;
    while i < n {
        let mut j = i;
        while j + 1 < n && all[j + 1].0 == all[i].0 {
            j += 1;
        }
        let rank = (i + j) as f64 / 2.0 + 1.0;
        let tied = (j - i + 1) as f64;
        ties += tied.powi(3) - tied;
        rank_sum_b += rank * all[i..=j].iter().filter(|(_, in_b)| *in_b).count() as f64;
        i = j + 1;
    }
    let (na, nb, n) = (na as f64, nb as f64, n as f64);
    let u = rank_sum_b - nb * (nb + 1.0) / 2.0;
    let mean = na * nb / 2.0;
    let variance = na * nb / 12.0 * ((n + 1.0) - ties / (n * (n - 1.0)));
    let p = if variance > 0.0 {
        let distance = ((u - mean).abs() - 0.5).max(0.0);
        erfc(distance / variance.sqrt() / std::f64::consts::SQRT_2).min(1.0)
    } else {
        1.0
    };
    Some(RankTest {
        p,
        superiority: u / (na * nb),
    })
}

/// Hodges–Lehmann shift between two groups on the log scale, as a ratio:
/// the median over all pairs of how much slower the second run is than the
/// first. 0.25 means the second group is typically 25% slower.
pub fn shift_ratio(a: &[f64], b: &[f64]) -> Option<f64> {
    if a.is_empty() || b.is_empty() {
        return None;
    }
    let a: Vec<f64> = thinned(a, PAIRWISE_MAX_POINTS)
        .into_iter()
        .map(log_scale)
        .collect();
    let b: Vec<f64> = thinned(b, PAIRWISE_MAX_POINTS)
        .into_iter()
        .map(log_scale)
        .collect();
    let mut differences = Vec::with_capacity(a.len() * b.len());
    for y in &b {
        differences.extend(a.iter().map(|x| y - x));
    }
    Some(median_unsorted(&mut differences).exp() - 1.0)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bin {
    pub low: f64,
    pub high: f64,
    pub count: usize,
}

/// Steps that read naturally as durations.
const DURATION_STEPS: [f64; 22] = [
    1.0, 2.0, 5.0, 10.0, 15.0, 20.0, 30.0, 60.0, 120.0, 300.0, 600.0, 900.0, 1200.0, 1800.0,
    3600.0, 7200.0, 10800.0, 21600.0, 43200.0, 86400.0, 172_800.0, 604_800.0,
];

/// The smallest readable duration step that splits `range` into at most `parts`.
pub fn duration_step(range: f64, parts: usize) -> f64 {
    let parts = parts.max(1) as f64;
    DURATION_STEPS
        .iter()
        .copied()
        .find(|step| range / step <= parts)
        .unwrap_or_else(|| (range / parts / 604_800.0).ceil() * 604_800.0)
}

/// Histogram of sorted values with readable bin edges and at most `bins` bins.
pub fn histogram(sorted: &[f64], bins: usize) -> Vec<Bin> {
    let (Some(&first), Some(&last)) = (sorted.first(), sorted.last()) else {
        return Vec::new();
    };
    let step = duration_step((last - first).max(1.0), bins.max(1));
    let start = (first / step).floor() * step;
    let count = (((last - start) / step).floor() as usize + 1).max(1);
    let edges: Vec<f64> = (0..=count).map(|i| start + step * i as f64).collect();
    count_into(sorted, &edges)
}

/// Readable edges that grow geometrically (1s, 2s, 5s, 10s, 20s, 30s, 1m, …).
const LOG_EDGES: [f64; 20] = [
    1.0, 2.0, 5.0, 10.0, 20.0, 30.0, 60.0, 120.0, 180.0, 300.0, 600.0, 900.0, 1200.0, 1800.0,
    3600.0, 7200.0, 14_400.0, 28_800.0, 57_600.0, 86_400.0,
];

/// Histogram with geometrically growing bins, for values spanning orders of
/// magnitude; adjacent edges are merged until at most `bins` remain.
pub fn log_histogram(sorted: &[f64], bins: usize) -> Vec<Bin> {
    let (Some(&first), Some(&last)) = (sorted.first(), sorted.last()) else {
        return Vec::new();
    };
    let low = LOG_EDGES
        .partition_point(|e| *e <= first)
        .saturating_sub(1)
        .min(LOG_EDGES.len() - 2);
    let high = LOG_EDGES
        .partition_point(|e| *e <= last)
        .clamp(low + 1, LOG_EDGES.len() - 1);
    let mut edges: Vec<f64> = LOG_EDGES[low..=high].to_vec();
    if first < edges[0] {
        edges.insert(0, 0.0);
    }
    if last >= *edges.last().unwrap_or(&0.0) {
        edges.push(last.max(1.0) * 2.0);
    }
    let bins = bins.max(1);
    while edges.len() - 1 > bins {
        // Merging every other edge keeps the bins geometric.
        let last_edge = edges[edges.len() - 1];
        edges = edges.into_iter().step_by(2).collect();
        if *edges.last().unwrap_or(&0.0) < last_edge {
            edges.push(last_edge);
        }
    }
    count_into(sorted, &edges)
}

fn count_into(sorted: &[f64], edges: &[f64]) -> Vec<Bin> {
    let mut bins: Vec<Bin> = edges
        .windows(2)
        .map(|w| Bin {
            low: w[0],
            high: w[1],
            count: 0,
        })
        .collect();
    for value in sorted {
        if let Some(index) = bin_of(&bins, *value) {
            bins[index].count += 1;
        }
    }
    bins
}

/// The bin a value falls in; the last bin includes its upper edge.
pub fn bin_of(bins: &[Bin], value: f64) -> Option<usize> {
    if bins.first().is_none_or(|b| value < b.low) {
        return None;
    }
    let index = bins.partition_point(|b| b.high <= value);
    if index < bins.len() {
        Some(index)
    } else {
        bins.last()
            .filter(|b| value <= b.high)
            .map(|_| bins.len() - 1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f64, b: f64, tolerance: f64) -> bool {
        (a - b).abs() <= tolerance
    }

    #[test]
    fn percentiles_interpolate_like_numpy() {
        let values = [1.0, 2.0, 3.0, 4.0];
        assert_eq!(percentile(&values, 0.5), 2.5);
        assert_eq!(percentile(&values, 0.9), 3.7);
        assert_eq!(percentile(&values, 0.0), 1.0);
        assert_eq!(percentile(&values, 1.0), 4.0);
        assert_eq!(percentile(&[7.0], 0.9), 7.0);
        assert!(percentile(&[], 0.5).is_nan());
    }

    #[test]
    fn summary_reports_spread() {
        let s = Summary::of([622.0, 45.0]).unwrap();
        assert_eq!(s.p50, 333.5);
        assert_eq!((s.min, s.max, s.count), (45.0, 622.0, 2));
        assert!((s.stddev - 408.0).abs() < 0.1);
        assert_eq!(Summary::of([]), None);
        assert_eq!(Summary::of([f64::NAN]), None);
    }

    #[test]
    fn linear_time_median_matches_sorting() {
        for values in [vec![3.0, 1.0, 2.0], vec![4.0, 1.0, 3.0, 2.0], vec![5.0]] {
            let expected = percentile(&sorted(values.clone()), 0.5);
            assert_eq!(median_unsorted(&mut values.clone()), expected);
        }
        assert!(median_unsorted(&mut []).is_nan());
    }

    #[test]
    fn percentile_rank_counts_ties_as_half() {
        let sorted = [1.0, 2.0, 2.0, 3.0];
        assert_eq!(percentile_rank(&sorted, 2.0), 0.5);
        assert_eq!(percentile_rank(&sorted, 0.0), 0.0);
        assert_eq!(percentile_rank(&sorted, 9.0), 1.0);
    }

    #[test]
    fn median_interval_uses_binomial_order_statistics() {
        let values: Vec<f64> = (1..=10).map(f64::from).collect();
        // n = 10: P(B ≤ 1) = 11/1024, so 2·P ≈ 2.1% ≤ 5% and k = 1.
        assert_eq!(median_ci95(&values), Some((2.0, 9.0)));
        let values: Vec<f64> = (1..=6).map(f64::from).collect();
        assert_eq!(median_ci95(&values), Some((1.0, 6.0)));
        assert_eq!(median_ci95(&values[..5]), None);
        // n = 100: the textbook ranks are 40 and 61 (one-based).
        let values: Vec<f64> = (1..=100).map(f64::from).collect();
        assert_eq!(median_ci95(&values), Some((40.0, 61.0)));
        let values: Vec<f64> = (1..=2000).map(f64::from).collect();
        let (low, high) = median_ci95(&values).unwrap();
        assert!(
            close(low, 957.0, 2.0) && close(high, 1044.0, 2.0),
            "{low} {high}"
        );
    }

    #[test]
    fn rolling_averages_skip_gaps() {
        let values = [Some(1.0), None, Some(3.0), Some(5.0), Some(7.0)];
        assert_eq!(
            rolling_mean(&values, 2),
            vec![Some(1.0), None, Some(2.0), Some(4.0), Some(6.0)]
        );
        assert_eq!(rolling_mean(&values, 0), vec![None; 5]);
        let values = [
            Some(1.0),
            Some(100.0),
            None,
            Some(2.0),
            Some(3.0),
            Some(1.0),
        ];
        assert_eq!(
            rolling_median(&values, 3),
            vec![Some(1.0), Some(50.5), None, Some(2.0), Some(3.0), Some(2.0)]
        );
        assert_eq!(rolling_median(&values, 0), vec![None; 6]);
    }

    #[test]
    fn outliers_are_judged_relative_to_typical_durations() {
        let mut values = vec![60.0, 65.0, 58.0, 70.0, 62.0, 61.0, 66.0, 59.0];
        let spread = Spread::of(values.iter().copied()).unwrap();
        assert_eq!(spread.classify(64.0), None);
        assert_eq!(
            spread.classify(1800.0).map(|o| o.direction),
            Some(Direction::Slow)
        );
        assert_eq!(
            spread.classify(2.0).map(|o| o.direction),
            Some(Direction::Fast)
        );
        // Identical values still let a different one stand out.
        values = vec![60.0; 8];
        values.push(61.0);
        let spread = Spread::of(values).unwrap();
        assert!(spread.classify(600.0).is_some());
        assert_eq!(Spread::of([1.0, 2.0, 3.0]), None);
    }

    #[test]
    fn trend_measures_relative_change_per_month() {
        // Doubling every 30 days.
        let points: Vec<(i64, f64)> = (0..12)
            .map(|day| {
                (
                    day * 86_400 * 3,
                    100.0 * 2f64.powf(day as f64 * 3.0 / 30.0) - 1.0,
                )
            })
            .collect();
        let trend = trend(&points).unwrap();
        assert!((trend.per_30_days - 1.0).abs() < 0.01, "{trend:?}");
        assert_eq!(super::trend(&points[..7]), None);
        // Under a month of history would extrapolate a monthly rate.
        assert_eq!(super::trend(&points[..10]), None);
        let same_day: Vec<_> = (0..10).map(|i| (i * 60, 10.0)).collect();
        assert_eq!(super::trend(&same_day), None);
    }

    #[test]
    fn trend_resists_single_slow_rebuilds() {
        let mut points: Vec<(i64, f64)> = (0..31).map(|day| (day * 86_400, 60.0)).collect();
        points[30].1 = 3600.0;
        assert!(trend(&points).unwrap().per_30_days.abs() < 1e-9);
    }

    #[test]
    fn theil_sen_fits_lines_through_noise() {
        let mut points: Vec<(f64, f64)> =
            (0..50).map(|x| (x as f64, 2.0 * x as f64 + 1.0)).collect();
        points[7].1 = 900.0;
        points[31].1 = -400.0;
        assert!(close(theil_sen(&points).unwrap(), 2.0, 1e-9));
        assert_eq!(theil_sen(&[(1.0, 1.0)]), None);
        assert_eq!(theil_sen(&[(1.0, 1.0), (1.0, 5.0)]), None);
    }

    #[test]
    fn recent_change_compares_medians() {
        let values = [10.0, 10.0, 10.0, 20.0, 20.0, 20.0];
        let (change, window) = recent_change(&values, 3).unwrap();
        assert_eq!((change, window), (1.0, 3));
        assert_eq!(recent_change(&values[..3], 3), None);
    }

    /// Deterministic noise in roughly ±`amplitude` (relative).
    fn noisy(base: f64, count: usize, amplitude: f64, seed: u64) -> Vec<f64> {
        let mut state = seed;
        (0..count)
            .map(|_| {
                state ^= state << 13;
                state ^= state >> 7;
                state ^= state << 17;
                let unit = (state % 10_000) as f64 / 10_000.0 * 2.0 - 1.0;
                base * (1.0 + amplitude * unit)
            })
            .collect()
    }

    #[test]
    fn levels_find_a_sustained_shift_but_not_noise() {
        let mut values = noisy(90.0, 30, 0.3, 7);
        values.extend(noisy(400.0, 25, 0.3, 11));
        let found = levels(&values);
        assert_eq!(found.len(), 2, "{found:?}");
        assert!((28..=32).contains(&found[1].start), "{found:?}");
        assert!(close(found[0].median, 90.0, 20.0) && close(found[1].median, 400.0, 80.0));
        // Pure noise, and noise with two lone spikes, stay one level.
        let mut flat = noisy(120.0, 60, 0.4, 3);
        assert_eq!(levels(&flat).len(), 1);
        flat[20] = 4000.0;
        flat[45] = 3500.0;
        assert_eq!(levels(&flat).len(), 1, "{:?}", levels(&flat));
        assert_eq!(levels(&[5.0; 4]).len(), 1);
        assert!(levels(&[]).is_empty());
        assert_eq!(levels(&[60.0; 40]).len(), 1);
        let mut steps = vec![60.0; 20];
        steps.extend([600.0; 20]);
        assert_eq!(levels(&steps).len(), 2);
        // A gentle drift (20% over 40 runs) is not a shift.
        let drift: Vec<f64> = (0..40).map(|i| 100.0 + f64::from(i) / 2.0).collect();
        assert_eq!(levels(&drift).len(), 1, "{:?}", levels(&drift));
    }

    #[test]
    fn ranks_and_spearman() {
        assert_eq!(ranks(&[10.0, 30.0, 20.0, 20.0]), vec![1.0, 4.0, 2.5, 2.5]);
        let x = [1.0, 2.0, 3.0, 4.0, 5.0];
        assert!(close(
            spearman(&x, &[2.0, 4.0, 9.0, 16.0, 100.0]).unwrap(),
            1.0,
            1e-12
        ));
        assert!(close(
            spearman(&x, &[5.0, 4.0, 3.0, 2.0, 1.0]).unwrap(),
            -1.0,
            1e-12
        ));
        assert_eq!(spearman(&x, &[1.0; 5]), None);
        assert_eq!(spearman(&x[..2], &x[..2]), None);
    }

    #[test]
    fn mann_whitney_matches_reference_values() {
        // SciPy: mannwhitneyu(b, a, method="asymptotic") gives U = 3.0 and,
        // with its default continuity correction, p ≈ 0.0601.
        let a = [19.0, 22.0, 16.0, 29.0, 24.0];
        let b = [20.0, 11.0, 17.0, 12.0, 9.0];
        let test = mann_whitney(&a, &b).unwrap();
        assert!(close(test.superiority, 0.12, 1e-9), "{test:?}");
        assert!(close(test.p, 0.0601, 0.0005), "{test:?}");
        let same = mann_whitney(&[5.0; 6], &[5.0; 6]).unwrap();
        assert_eq!((same.p, same.superiority), (1.0, 0.5));
        assert_eq!(mann_whitney(&[1.0], &[2.0, 3.0]), None);
        assert!(close(erfc(0.0), 1.0, 1e-7) && close(erfc(1.0), 0.157_299_2, 1e-6));
    }

    #[test]
    fn shift_ratio_is_a_typical_relative_difference() {
        let a = [60.0, 62.0, 58.0, 61.0, 59.0];
        let b: Vec<f64> = a.iter().map(|v| (v + 1.0) * 2.0 - 1.0).collect();
        assert!(close(shift_ratio(&a, &b).unwrap(), 1.0, 1e-9));
        assert!(close(shift_ratio(&b, &a).unwrap(), -0.5, 1e-9));
        assert_eq!(shift_ratio(&[], &a), None);
    }

    #[test]
    fn histogram_uses_readable_edges() {
        let values = sorted([5.0, 42.0, 61.0, 125.0, 599.0]);
        let bins = histogram(&values, 6);
        assert_eq!(bins[0].low, 0.0);
        assert_eq!(bins[0].high - bins[0].low, 120.0);
        assert_eq!(bins.iter().map(|b| b.count).sum::<usize>(), 5);
        assert!(bins.len() <= 6);
        assert!(histogram(&[], 5).is_empty());
        assert_eq!(histogram(&[3.0, 3.0], 5)[0].count, 2);
        assert_eq!(duration_step(600.0, 5), 120.0);
        assert_eq!(bin_of(&bins, 61.0), Some(0));
        assert_eq!(bin_of(&bins, 125.0), Some(1));
        assert_eq!(bin_of(&bins, 600.0), Some(bins.len() - 1));
        assert_eq!(bin_of(&bins, -1.0), None);
    }

    #[test]
    fn log_histogram_spans_orders_of_magnitude() {
        let values = sorted([3.0, 25.0, 40.0, 70.0, 90.0, 400.0, 2000.0]);
        let bins = log_histogram(&values, 12);
        assert_eq!(bins.iter().map(|b| b.count).sum::<usize>(), values.len());
        assert!(bins.windows(2).all(|w| w[0].high == w[1].low));
        assert!(bins.len() <= 12);
        assert!(bins.first().unwrap().low <= 3.0 && bins.last().unwrap().high >= 2000.0);
        let few = log_histogram(&values, 3);
        assert!(few.len() <= 3, "{few:?}");
        assert_eq!(few.iter().map(|b| b.count).sum::<usize>(), values.len());
        assert!(log_histogram(&[], 4).is_empty());
        assert_eq!(
            log_histogram(&[0.0], 4)
                .iter()
                .map(|b| b.count)
                .sum::<usize>(),
            1
        );
    }
}

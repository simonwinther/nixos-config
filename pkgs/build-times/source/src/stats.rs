//! Descriptive and robust statistics over rebuild durations.
//!
//! Durations are right-skewed: most rebuilds reuse the store and finish in
//! seconds, while a changed toolchain takes many minutes. Outliers and trends
//! are therefore judged on a log scale, where a doubling counts the same at any
//! size, and summaries report percentiles rather than relying on the mean.

/// Summary of a set of durations in seconds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Summary {
    pub count: usize,
    pub sum: f64,
    pub mean: f64,
    pub stddev: f64,
    pub min: f64,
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
fn median_unsorted(values: &mut [f64]) -> f64 {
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

/// Trailing mean of the last `window` present values at each position; gaps
/// stay gaps so activations missing from a build do not drag the mean to zero.
pub fn rolling_mean(values: &[Option<f64>], window: usize) -> Vec<Option<f64>> {
    let mut out = Vec::with_capacity(values.len());
    if window == 0 {
        out.resize(values.len(), None);
        return out;
    }
    let mut recent = std::collections::VecDeque::with_capacity(window);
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

/// Duration on the scale outliers and trends are judged on.
fn log_scale(seconds: f64) -> f64 {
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

/// Points beyond this are thinned evenly so the pairwise slope stays cheap.
const TREND_MAX_POINTS: usize = 1000;
const SECONDS_PER_DAY: f64 = 86_400.0;
/// A monthly rate is only reported from at least a month of rebuilds.
pub const TREND_MIN_DAYS: i64 = 30;
pub const TREND_MIN_SAMPLES: usize = 8;

/// Theil–Sen slope of log durations over time: the median of all pairwise
/// slopes, which a few unusual rebuilds cannot swing.
pub fn trend(points: &[(i64, f64)]) -> Option<Trend> {
    if points.len() < TREND_MIN_SAMPLES {
        return None;
    }
    let span = points.iter().map(|p| p.0).max()? - points.iter().map(|p| p.0).min()?;
    if span < TREND_MIN_DAYS * 86_400 {
        return None;
    }
    let stride = points.len().div_ceil(TREND_MAX_POINTS);
    let thinned: Vec<(f64, f64)> = points
        .iter()
        .step_by(stride)
        .map(|&(t, v)| (t as f64 / SECONDS_PER_DAY, log_scale(v)))
        .collect();
    let mut slopes = Vec::with_capacity(thinned.len() * (thinned.len() - 1) / 2);
    for (i, a) in thinned.iter().enumerate() {
        for b in &thinned[i + 1..] {
            let dx = b.0 - a.0;
            if dx.abs() > 1e-9 {
                slopes.push((b.1 - a.1) / dx);
            }
        }
    }
    if slopes.is_empty() {
        return None;
    }
    let middle = slopes.len() / 2;
    let (_, slope, _) = slopes.select_nth_unstable_by(middle, f64::total_cmp);
    Some(Trend {
        per_30_days: (*slope * 30.0).exp() - 1.0,
        samples: thinned.len(),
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
    let mut out: Vec<Bin> = (0..count)
        .map(|i| Bin {
            low: start + step * i as f64,
            high: start + step * (i + 1) as f64,
            count: 0,
        })
        .collect();
    for value in sorted {
        let index = (((value - start) / step).floor() as usize).min(count - 1);
        out[index].count += 1;
    }
    out
}

/// The bin a value falls in; the last bin includes its upper edge.
pub fn bin_of(bins: &[Bin], value: f64) -> Option<usize> {
    if bins.first().is_none_or(|b| value < b.low) {
        return None;
    }
    bins.iter().position(|b| value < b.high).or_else(|| {
        bins.last()
            .filter(|b| value <= b.high)
            .map(|_| bins.len() - 1)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn rolling_mean_skips_gaps() {
        let values = [Some(1.0), None, Some(3.0), Some(5.0), Some(7.0)];
        assert_eq!(
            rolling_mean(&values, 2),
            vec![Some(1.0), None, Some(2.0), Some(4.0), Some(6.0)]
        );
        assert_eq!(rolling_mean(&values, 0), vec![None; 5]);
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
    fn recent_change_compares_medians() {
        let values = [10.0, 10.0, 10.0, 20.0, 20.0, 20.0];
        let (change, window) = recent_change(&values, 3).unwrap();
        assert_eq!((change, window), (1.0, 3));
        assert_eq!(recent_change(&values[..3], 3), None);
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
}

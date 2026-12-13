//! Two groups of rebuilds side by side: before and after a baseline or level
//! shift, the latest days against the days before, or one tool against
//! another. Differences are judged with rank-based statistics, which suit
//! skewed durations: the Hodges–Lehmann shift says how much slower or faster
//! one group typically is, and the Mann–Whitney test whether that could be
//! chance.

use crate::{
    analysis::{Analysis, DAY, Metric},
    format,
    history::{History, Timestamp},
    stats::{self, RankTest, Summary},
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Versus {
    /// Before and from the pinned baseline, the last level shift, or the
    /// last `flake.lock` update, whichever is known first.
    #[default]
    Split,
    /// The latest span against the span before it.
    Recent(i64),
    Tools,
}

impl Versus {
    pub const ALL: [Self; 4] = [
        Self::Split,
        Self::Recent(7 * DAY),
        Self::Recent(30 * DAY),
        Self::Tools,
    ];

    pub fn next(self) -> Self {
        let index = Self::ALL.iter().position(|v| *v == self).unwrap_or(0);
        Self::ALL[(index + 1) % Self::ALL.len()]
    }

    pub fn label(self) -> String {
        match self {
            Self::Split => "before / after".into(),
            Self::Recent(span) => format!("last {}d / previous", span / DAY),
            Self::Tools => "tools".into(),
        }
    }
}

/// One group of successful rebuilds.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Side {
    pub label: String,
    /// Row positions in the analysis.
    pub positions: Vec<usize>,
    pub first: Option<Timestamp>,
    pub last: Option<Timestamp>,
    pub sorted: [Vec<f64>; 3],
    pub summaries: [Option<Summary>; 3],
}

impl Side {
    fn new(label: String, positions: Vec<usize>, history: &History, analysis: &Analysis) -> Self {
        let mut values: [Vec<f64>; 3] = Default::default();
        let mut started = Vec::with_capacity(positions.len());
        for &position in &positions {
            let rebuild = &history.rebuilds[analysis.rows[position] as usize];
            started.push(rebuild.started);
            for metric in Metric::ALL {
                values[metric.index()].extend(metric.value(rebuild));
            }
        }
        let sorted = values.map(stats::sorted);
        Self {
            label,
            first: started.iter().min().copied(),
            last: started.iter().max().copied(),
            summaries: [0, 1, 2].map(|i| Summary::of_sorted(&sorted[i])),
            sorted,
            positions,
        }
    }

    pub fn summary(&self, metric: Metric) -> Option<&Summary> {
        self.summaries[metric.index()].as_ref()
    }

    pub fn span(&self) -> String {
        match (self.first, self.last) {
            (Some(first), Some(last)) => format!(
                "{} – {}",
                format::time(first, "%d %b"),
                format::time(last, "%d %b")
            ),
            _ => "—".into(),
        }
    }
}

/// How the second group differs from the first for one metric.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Contrast {
    /// Relative change of the median.
    pub median_change: Option<f64>,
    /// Hodges–Lehmann shift as a ratio (0.3 = typically 30% slower).
    pub shift: Option<f64>,
    pub test: Option<RankTest>,
}

impl Contrast {
    fn of(a: &[f64], b: &[f64]) -> Self {
        let median = |v: &[f64]| (!v.is_empty()).then(|| stats::percentile(v, 0.5));
        Self {
            median_change: median(a)
                .zip(median(b))
                .filter(|(a, _)| *a > 0.0)
                .map(|(a, b)| b / a - 1.0),
            shift: stats::shift_ratio(a, b),
            test: stats::mann_whitney(a, b),
        }
    }

    /// Whether the difference is unlikely to be chance at the 5% level.
    pub fn significant(&self) -> bool {
        self.test.is_some_and(|t| t.p < 0.05)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Comparison {
    pub versus: Versus,
    /// How the groups were chosen.
    pub basis: String,
    pub a: Side,
    pub b: Side,
    pub contrasts: [Contrast; 3],
}

impl Comparison {
    pub fn contrast(&self, metric: Metric) -> &Contrast {
        &self.contrasts[metric.index()]
    }

    /// One sentence on the chosen metric, for reports and the status line.
    pub fn verdict(&self, metric: Metric) -> String {
        let contrast = self.contrast(metric);
        let (Some(shift), Some(test)) = (contrast.shift, contrast.test) else {
            return format!("Too few {} values to compare.", metric.label());
        };
        let (b, a, p) = (
            capitalize(&self.b.label),
            &self.a.label,
            format::p_value(test.p),
        );
        let metric = metric.label();
        if shift.abs() < 0.005 {
            return format!("{b}, {metric} runs typically take as long as {a} ({p}).");
        }
        let direction = if shift > 0.0 { "slower" } else { "faster" };
        let size = format::change(shift.abs())
            .trim_start_matches('+')
            .to_owned();
        let confidence = if test.p < 0.05 {
            "unlikely to be chance"
        } else {
            "within chance"
        };
        format!("{b}, {metric} runs are typically {size} {direction} than {a} ({p}, {confidence}).")
    }
}

fn capitalize(text: &str) -> String {
    let mut chars = text.chars();
    chars
        .next()
        .map(|c| c.to_uppercase().chain(chars).collect())
        .unwrap_or_default()
}

/// Splits the successful rows as `versus` asks; the error explains why a
/// comparison is not possible in the current view.
pub fn compare(
    history: &History,
    analysis: &Analysis,
    versus: Versus,
    baseline: Option<u32>,
    now: Timestamp,
) -> Result<Comparison, String> {
    let successful: Vec<usize> = (0..analysis.rows.len())
        .filter(|&p| history.rebuilds[analysis.rows[p] as usize].succeeded())
        .collect();
    let started = |p: usize| history.rebuilds[analysis.rows[p] as usize].started;
    let (basis, a_label, b_label, a, b): (String, String, String, Vec<usize>, Vec<usize>) =
        match versus {
            Versus::Split => {
                let (basis, at) = split_point(history, analysis, baseline)?;
                let when = format::time(started(at), "%d %b %H:%M");
                let (a, b) = successful.iter().partition(|&&p| p < at);
                (
                    basis,
                    format!("before {when}"),
                    format!("since {when}"),
                    a,
                    b,
                )
            }
            Versus::Recent(span) => {
                let (a, b) = successful
                    .iter()
                    .filter(|&&p| started(p) >= now - 2 * span)
                    .partition(|&&p| started(p) < now - span);
                let days = span / DAY;
                (
                    format!("the last {days} days against the {days} before"),
                    format!("previous {days}d"),
                    format!("last {days}d"),
                    a,
                    b,
                )
            }
            Versus::Tools => {
                let tools: Vec<_> = analysis.tools.iter().filter(|t| t.succeeded > 0).collect();
                let [first, second, ..] = tools.as_slice() else {
                    return Err(
                        "Only one tool in this view; f shows all tools, v the next comparison."
                            .into(),
                    );
                };
                let of = |tool| {
                    successful
                        .iter()
                        .copied()
                        .filter(|&p| history.rebuilds[analysis.rows[p] as usize].tool == tool)
                        .collect::<Vec<_>>()
                };
                (
                    "one tool against the other; pinned builds use --max-jobs 1".into(),
                    history.tool_name(first.tool).to_owned(),
                    history.tool_name(second.tool).to_owned(),
                    of(first.tool),
                    of(second.tool),
                )
            }
        };
    if a.is_empty() || b.is_empty() {
        let empty = if a.is_empty() { &a_label } else { &b_label };
        return Err(format!(
            "No successful rebuilds {empty} in this view; p widens the period, v tries another comparison."
        ));
    }
    let a = Side::new(a_label, a, history, analysis);
    let b = Side::new(b_label, b, history, analysis);
    let contrasts = [0, 1, 2].map(|i| Contrast::of(&a.sorted[i], &b.sorted[i]));
    Ok(Comparison {
        versus,
        basis,
        a,
        b,
        contrasts,
    })
}

/// Where a before/after comparison splits, and why there.
fn split_point(
    history: &History,
    analysis: &Analysis,
    baseline: Option<u32>,
) -> Result<(String, usize), String> {
    if analysis.rows.len() < 2 {
        return Err("A comparison needs at least two rebuilds in view.".into());
    }
    if let Some(position) = baseline.and_then(|i| analysis.position(i)) {
        return Ok(("split at the pinned baseline (b)".into(), position));
    }
    let levels = &analysis.view(history, Metric::Build).levels;
    if let Some(level) = levels.last().filter(|_| levels.len() > 1) {
        return Ok((
            "split at the last level shift in build time".into(),
            level.start,
        ));
    }
    if let Some(&position) = analysis.lock_changes.last() {
        return Ok(("split at the last flake.lock update".into(), position));
    }
    Ok((
        "first half against second half; b pins a baseline to split at".into(),
        analysis.rows.len() / 2,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        analysis::{Filter, Smoother},
        fixtures::at,
        logs::Facts,
    };

    fn history(days: u32, seconds: impl Fn(u32) -> u32) -> History {
        let mut text = String::new();
        for day in 1..=days {
            let date = chrono::NaiveDate::from_ymd_opt(2026, 10, 1).unwrap()
                + chrono::Days::new(u64::from(day));
            let via = if day % 3 == 0 { ",nh" } else { "" };
            text += &format!("{date}T10:00:00Z,build,{},0{via}\n", seconds(day));
            text += &format!("{date}T10:30:00Z,activate,20,0{via}\n");
        }
        History::parse(&text)
    }

    fn analysis(history: &History) -> Analysis {
        Analysis::new(
            history,
            &Filter::default(),
            &Facts::default(),
            Smoother::Off,
            0,
        )
    }

    #[test]
    fn splits_at_the_baseline_and_finds_the_shift() {
        let history = history(30, |day| if day > 15 { 300 + day } else { 100 + day });
        let analysis = analysis(&history);
        let split = compare(&history, &analysis, Versus::Split, Some(15), 0).unwrap();
        assert_eq!((split.a.positions.len(), split.b.positions.len()), (15, 15));
        assert!(split.basis.contains("baseline"));
        let build = split.contrast(Metric::Build);
        assert!(build.significant());
        assert!(build.shift.unwrap() > 1.5, "{build:?}");
        assert!(split.verdict(Metric::Build).contains("slower"));
        let activation = split.contrast(Metric::Activation);
        assert!(!activation.significant());
        assert!(
            split.verdict(Metric::Activation).contains("as long as"),
            "{}",
            split.verdict(Metric::Activation)
        );
        // Without a baseline the level shift is found instead.
        let found = compare(&history, &analysis, Versus::Split, None, 0).unwrap();
        assert!(found.basis.contains("level shift"), "{}", found.basis);
        assert_eq!(found.b.positions.first(), Some(&15));
    }

    #[test]
    fn compares_recent_days_and_tools() {
        let history = history(30, |day| 100 + day);
        let analysis = analysis(&history);
        let now = at("2026-11-01T00:00:00Z");
        let recent = compare(&history, &analysis, Versus::Recent(7 * DAY), None, now).unwrap();
        assert_eq!(recent.b.positions.len(), 7);
        assert_eq!(recent.a.positions.len(), 7);
        assert!(recent.contrast(Metric::Build).shift.unwrap() > 0.0);
        let tools = compare(&history, &analysis, Versus::Tools, None, now).unwrap();
        assert_eq!(
            (tools.a.label.as_str(), tools.b.label.as_str()),
            ("pinned", "nh")
        );
        assert_eq!(tools.a.positions.len() + tools.b.positions.len(), 30);
        let far = at("2027-06-01T00:00:00Z");
        assert!(compare(&history, &analysis, Versus::Recent(7 * DAY), None, far).is_err());
    }

    #[test]
    fn explains_when_no_comparison_is_possible() {
        let history = History::parse("2026-11-01T10:00:00Z,build,60,0\n");
        let analysis = analysis(&history);
        assert!(compare(&history, &analysis, Versus::Split, None, 0).is_err());
        assert!(compare(&history, &analysis, Versus::Tools, None, 0).is_err());
        assert_eq!(Versus::Tools.next(), Versus::Split);
    }
}

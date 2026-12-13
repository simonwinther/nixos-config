//! Filters the history and derives everything the views show from it.
//!
//! An [`Analysis`] is computed once per filter or metric change, so drawing a
//! frame only indexes into precomputed vectors.

use crate::{
    format,
    history::{History, Kind, Rebuild, Timestamp, ToolId},
    stats::{self, Outlier, Spread, Summary, Trend},
};
use chrono::{Datelike, Days, NaiveDate};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Metric {
    #[default]
    Build,
    Activation,
    Total,
}

impl Metric {
    pub const ALL: [Self; 3] = [Self::Build, Self::Activation, Self::Total];

    pub fn label(self) -> &'static str {
        match self {
            Self::Build => "build",
            Self::Activation => "activation",
            Self::Total => "total",
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::Build => Self::Activation,
            Self::Activation => Self::Total,
            Self::Total => Self::Build,
        }
    }

    /// The duration this metric measures, for successful rebuilds that have it.
    pub fn value(self, rebuild: &Rebuild) -> Option<f64> {
        if !rebuild.succeeded() {
            return None;
        }
        match self {
            Self::Build => rebuild.build_seconds().map(f64::from),
            Self::Activation => rebuild.activation.map(|a| f64::from(a.seconds)),
            Self::Total => Some(f64::from(rebuild.total_seconds())),
        }
    }
}

/// How far back rebuilds are included, relative to now.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Period {
    #[default]
    All,
    Last(i64),
}

const DAY: i64 = 86_400;

impl Period {
    const PRESETS: [Self; 5] = [
        Self::All,
        Self::Last(7 * DAY),
        Self::Last(30 * DAY),
        Self::Last(90 * DAY),
        Self::Last(365 * DAY),
    ];

    pub fn next(self) -> Self {
        let index = Self::PRESETS.iter().position(|p| *p == self);
        Self::PRESETS[index.map_or(0, |i| (i + 1) % Self::PRESETS.len())]
    }

    pub fn label(self) -> String {
        match self {
            Self::All => "all time".into(),
            Self::Last(seconds) if seconds % DAY == 0 => format!("last {}d", seconds / DAY),
            Self::Last(seconds) => format!("last {}h", seconds / 3600),
        }
    }

    /// Reads spans such as `12h`, `7d`, `4w`, `6m` (30-day months) and `1y`.
    pub fn parse(text: &str) -> Option<Self> {
        if text == "all" {
            return Some(Self::All);
        }
        let split = text.find(|c: char| !c.is_ascii_digit())?;
        let (number, unit) = text.split_at(split);
        let number: i64 = number.parse().ok().filter(|n| *n > 0)?;
        let unit = match unit {
            "h" => 3600,
            "d" => DAY,
            "w" => 7 * DAY,
            "m" => 30 * DAY,
            "y" => 365 * DAY,
            _ => return None,
        };
        number.checked_mul(unit).map(Self::Last)
    }

    fn admits(self, started: Timestamp, now: Timestamp) -> bool {
        match self {
            Self::All => true,
            Self::Last(span) => started >= now - span,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Filter {
    pub tool: Option<ToolId>,
    pub period: Period,
    /// Show failed rebuilds in the timeline and table; statistics always
    /// describe successful ones.
    pub include_failed: bool,
}

impl Filter {
    fn admits(&self, rebuild: &Rebuild, now: Timestamp) -> bool {
        self.tool.is_none_or(|tool| rebuild.tool == tool)
            && self.period.admits(rebuild.started, now)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ToolSummary {
    pub tool: ToolId,
    pub attempts: usize,
    pub succeeded: usize,
    pub build: Option<Summary>,
    pub activation: Option<Summary>,
    /// Share of build-plus-activation time spent activating.
    pub activation_share: Option<f64>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Week {
    pub monday: NaiveDate,
    pub count: usize,
    pub median: Option<f64>,
}

impl Week {
    pub fn label(&self) -> String {
        format!("W{:02}", self.monday.iso_week().week())
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Analysis {
    pub metric: Metric,
    /// History indices shown in the timeline, oldest first.
    pub rows: Vec<u32>,
    /// The metric for each row; `None` for failures and missing activations.
    pub values: Vec<Option<f64>>,
    pub rolling: Vec<Option<f64>>,
    pub outliers: Vec<Option<Outlier>>,
    pub outlier_count: usize,
    /// Present metric values, ascending, for percentile ranks.
    pub sorted: Vec<f64>,
    pub summaries: [Option<Summary>; 3],
    pub spread: Option<Spread>,
    pub trend: Option<Trend>,
    /// Median of the latest runs against the runs before them.
    pub recent: Option<(f64, usize)>,
    pub tools: Vec<ToolSummary>,
    pub attempts: usize,
    pub failures: usize,
    pub failed_seconds: f64,
    pub updates: usize,
    pub weeks: Vec<Week>,
}

/// Runs compared by [`Analysis::recent`] on each side.
const RECENT_WINDOW: usize = 10;

impl Analysis {
    pub fn new(
        history: &History,
        filter: &Filter,
        metric: Metric,
        rolling_window: usize,
        now: Timestamp,
    ) -> Self {
        let mut analysis = Self {
            metric,
            ..Self::default()
        };
        let mut per_metric: [Vec<f64>; 3] = Default::default();
        let mut per_tool: Vec<ToolAccumulator> = Vec::new();
        for (index, rebuild) in history.rebuilds.iter().enumerate() {
            if !filter.admits(rebuild, now) {
                continue;
            }
            analysis.attempts += 1;
            let tool = &mut accumulator(&mut per_tool, rebuild.tool);
            tool.add(rebuild);
            if rebuild.succeeded() {
                analysis.updates += usize::from(rebuild.kind == Kind::Update);
                for (values, m) in per_metric.iter_mut().zip(Metric::ALL) {
                    values.extend(m.value(rebuild));
                }
            } else {
                analysis.failures += 1;
                analysis.failed_seconds += f64::from(rebuild.seconds);
            }
            if rebuild.succeeded() || filter.include_failed {
                analysis.rows.push(index as u32);
                analysis.values.push(metric.value(rebuild));
            }
        }

        let sorted_per_metric = per_metric.map(stats::sorted);
        // The rows' values are the chosen metric over the same successful rebuilds.
        analysis.sorted = sorted_per_metric[metric as usize].clone();
        analysis.spread = Spread::of_sorted(&analysis.sorted);
        if let Some(spread) = analysis.spread {
            analysis.outliers = analysis
                .values
                .iter()
                .map(|v| v.and_then(|v| spread.classify(v)))
                .collect();
        } else {
            analysis.outliers = vec![None; analysis.values.len()];
        }
        analysis.outlier_count = analysis.outliers.iter().flatten().count();
        analysis.rolling = stats::rolling_mean(&analysis.values, rolling_window);
        let points: Vec<(i64, f64)> = analysis
            .rows
            .iter()
            .zip(&analysis.values)
            .filter_map(|(&i, v)| Some((history.rebuilds[i as usize].started, (*v)?)))
            .collect();
        analysis.trend = stats::trend(&points);
        let present: Vec<f64> = analysis.values.iter().flatten().copied().collect();
        analysis.recent = stats::recent_change(&present, RECENT_WINDOW);
        analysis.weeks = weeks(history, &analysis.rows, &analysis.values);
        for (summary, sorted) in analysis.summaries.iter_mut().zip(&sorted_per_metric) {
            *summary = Summary::of_sorted(sorted);
        }
        per_tool.sort_by_key(|t| t.tool);
        analysis.tools = per_tool.into_iter().map(ToolAccumulator::finish).collect();
        analysis
    }

    pub fn summary(&self, metric: Metric) -> Option<&Summary> {
        self.summaries[metric as usize].as_ref()
    }

    pub fn successful(&self) -> usize {
        self.attempts - self.failures
    }

    /// Position of a history index among the rows.
    pub fn position(&self, index: u32) -> Option<usize> {
        self.rows.binary_search(&index).ok()
    }
}

struct ToolAccumulator {
    tool: ToolId,
    attempts: usize,
    succeeded: usize,
    build: Vec<f64>,
    activation: Vec<f64>,
    paired_build: f64,
    paired_activation: f64,
}

fn accumulator(tools: &mut Vec<ToolAccumulator>, tool: ToolId) -> &mut ToolAccumulator {
    let index = match tools.iter().position(|t| t.tool == tool) {
        Some(index) => index,
        None => {
            tools.push(ToolAccumulator {
                tool,
                attempts: 0,
                succeeded: 0,
                build: Vec::new(),
                activation: Vec::new(),
                paired_build: 0.0,
                paired_activation: 0.0,
            });
            tools.len() - 1
        }
    };
    &mut tools[index]
}

impl ToolAccumulator {
    fn add(&mut self, rebuild: &Rebuild) {
        self.attempts += 1;
        if !rebuild.succeeded() {
            return;
        }
        self.succeeded += 1;
        self.build.extend(Metric::Build.value(rebuild));
        if let (Some(build), Some(activation)) = (rebuild.build_seconds(), rebuild.activation) {
            self.activation.push(f64::from(activation.seconds));
            self.paired_build += f64::from(build);
            self.paired_activation += f64::from(activation.seconds);
        }
    }

    fn finish(self) -> ToolSummary {
        let paired = self.paired_build + self.paired_activation;
        ToolSummary {
            tool: self.tool,
            attempts: self.attempts,
            succeeded: self.succeeded,
            build: Summary::of(self.build),
            activation: Summary::of(self.activation),
            activation_share: (paired > 0.0).then(|| self.paired_activation / paired),
        }
    }
}

/// Weekly medians from the first to the last row, including empty weeks.
fn weeks(history: &History, rows: &[u32], values: &[Option<f64>]) -> Vec<Week> {
    let mut out: Vec<Week> = Vec::new();
    let mut medians: Vec<f64> = Vec::new();
    // Rows are chronological, so the local calendar is consulted once per week.
    let mut current_end: Option<Timestamp> = None;
    let finish = |out: &mut Vec<Week>, medians: &mut Vec<f64>| {
        if let Some(week) = out.last_mut() {
            week.median = Summary::of(medians.drain(..)).map(|s| s.p50);
        }
    };
    for (&row, value) in rows.iter().zip(values) {
        let started = history.rebuilds[row as usize].started;
        if current_end.is_none_or(|end| started >= end) {
            finish(&mut out, &mut medians);
            let monday = monday_of(started);
            if let Some(previous) = out.last().map(|w| w.monday) {
                let mut gap = previous + Days::new(7);
                while gap < monday {
                    out.push(Week {
                        monday: gap,
                        count: 0,
                        median: None,
                    });
                    gap = gap + Days::new(7);
                }
            }
            out.push(Week {
                monday,
                count: 0,
                median: None,
            });
            current_end = Some(local_midnight(monday + Days::new(7)));
        }
        if let Some(week) = out.last_mut() {
            week.count += 1;
        }
        medians.extend(*value);
    }
    finish(&mut out, &mut medians);
    out
}

fn monday_of(started: Timestamp) -> NaiveDate {
    let date = format::local(started).date_naive();
    date - Days::new(u64::from(date.weekday().num_days_from_monday()))
}

/// The instant a local date begins; a midnight skipped by a DST change
/// resolves to the earliest valid time after it.
fn local_midnight(date: NaiveDate) -> Timestamp {
    use chrono::{Local, TimeZone};
    let midnight = date.and_hms_opt(0, 0, 0).unwrap_or_default();
    (0..4)
        .find_map(|hour| {
            Local
                .from_local_datetime(&(midnight + chrono::Duration::hours(hour)))
                .earliest()
        })
        .map_or_else(|| midnight.and_utc().timestamp(), |t| t.timestamp())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::{SAMPLE, at};

    fn analyse(filter: &Filter, metric: Metric) -> (History, Analysis) {
        let history = History::parse(SAMPLE);
        let analysis = Analysis::new(&history, filter, metric, 2, at("2026-11-05T00:00:00Z"));
        (history, analysis)
    }

    #[test]
    fn summarizes_successful_rebuilds_per_metric() {
        let (_, analysis) = analyse(&Filter::default(), Metric::Build);
        assert_eq!(analysis.rows.len(), 3);
        assert_eq!(analysis.summary(Metric::Build).unwrap().p50, 90.0);
        assert_eq!(analysis.summary(Metric::Activation).unwrap().count, 2);
        assert_eq!(analysis.summary(Metric::Total).unwrap().max, 744.0);
        assert_eq!((analysis.attempts, analysis.failures), (4, 1));
        assert_eq!(analysis.failed_seconds, 5.0);
        assert_eq!(analysis.rolling[2], Some(67.5));
    }

    #[test]
    fn filters_by_tool_period_and_failure() {
        let history = History::parse(SAMPLE);
        let nh = history.tool_named("nh");
        let filter = Filter {
            tool: nh,
            ..Filter::default()
        };
        let (_, analysis) = analyse(&filter, Metric::Build);
        assert_eq!(analysis.rows.len(), 1);
        let filter = Filter {
            period: Period::Last(DAY * 2),
            include_failed: true,
            ..Filter::default()
        };
        let (_, analysis) = analyse(&filter, Metric::Build);
        assert_eq!(analysis.rows.len(), 2);
        let filter = Filter {
            include_failed: true,
            ..Filter::default()
        };
        let (_, analysis) = analyse(&filter, Metric::Activation);
        assert_eq!(analysis.rows.len(), 4);
        assert_eq!(analysis.values.iter().flatten().count(), 2);
    }

    #[test]
    fn per_tool_breakdown_and_weeks() {
        let (history, analysis) = analyse(&Filter::default(), Metric::Build);
        let names: Vec<_> = analysis
            .tools
            .iter()
            .map(|t| history.tool_name(t.tool))
            .collect();
        assert_eq!(names, ["pinned", "nh"]);
        let pinned = &analysis.tools[0];
        assert_eq!((pinned.attempts, pinned.succeeded), (3, 2));
        let share = pinned.activation_share.unwrap();
        assert!((share - 122.0 / 744.0).abs() < 1e-9);
        assert!(!analysis.weeks.is_empty());
        assert_eq!(analysis.weeks.iter().map(|w| w.count).sum::<usize>(), 3);
    }

    #[test]
    fn flags_outliers_among_many_rebuilds() {
        let mut text = String::new();
        for day in 1..=20 {
            let seconds = if day == 13 { 4000 } else { 60 + day };
            text += &format!("2026-11-{day:02}T10:00:00Z,build,{seconds},0\n");
        }
        let history = History::parse(&text);
        let analysis = Analysis::new(
            &history,
            &Filter::default(),
            Metric::Build,
            5,
            at("2026-12-01T00:00:00Z"),
        );
        assert_eq!(analysis.outlier_count, 1);
        assert!(analysis.outliers[12].is_some());
        // Twenty days are too few for a monthly trend.
        assert!(analysis.trend.is_none());
        assert!(analysis.recent.is_some());
    }

    #[test]
    fn periods_cycle_and_parse() {
        assert_eq!(Period::All.next(), Period::Last(7 * DAY));
        assert_eq!(Period::Last(365 * DAY).next(), Period::All);
        assert_eq!(Period::Last(3 * DAY).next(), Period::All);
        assert_eq!(Period::parse("4w"), Some(Period::Last(28 * DAY)));
        assert_eq!(Period::parse("12h"), Some(Period::Last(12 * 3600)));
        assert_eq!(Period::parse("all"), Some(Period::All));
        assert_eq!(Period::parse("0d"), None);
        assert_eq!(Period::parse("7"), None);
        assert_eq!(Period::parse("d"), None);
        assert_eq!(Period::Last(30 * DAY).label(), "last 30d");
    }
}

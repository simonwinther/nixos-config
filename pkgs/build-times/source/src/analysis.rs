//! Filters the history and derives everything the views show from it.
//!
//! An [`Analysis`] holds what every metric shares (the filtered rows, counts,
//! percentiles and per-tool figures). What depends on the chosen metric, such
//! as outliers, levels and calendar buckets, lives in a [`MetricView`] that is
//! computed the first time it is asked for, so switching metrics back and
//! forth costs nothing after the first visit. Drawing a frame only indexes
//! into these precomputed vectors.

use crate::{
    format,
    history::{ActivationKind, History, Kind, Outcome, Rebuild, Timestamp, ToolId},
    logs::Facts,
    stats::{self, Level, Outlier, Spread, Summary, Trend},
};
use chrono::{Datelike, Days, Months, NaiveDate};
use std::{cell::OnceCell, fmt::Write};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Metric {
    #[default]
    Build,
    Activation,
    Total,
}

impl Metric {
    pub const ALL: [Self; 3] = [Self::Build, Self::Activation, Self::Total];

    pub fn index(self) -> usize {
        self as usize
    }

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

/// The line drawn through the durations to show what is typical lately.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Smoother {
    Median(usize),
    Mean(usize),
    /// Stretches of stable typical duration found by [`stats::levels`].
    Levels,
    Off,
}

impl Default for Smoother {
    fn default() -> Self {
        Self::CYCLE[0]
    }
}

impl Smoother {
    pub const CYCLE: [Self; 7] = [
        Self::Median(5),
        Self::Median(10),
        Self::Mean(5),
        Self::Mean(10),
        Self::Mean(20),
        Self::Levels,
        Self::Off,
    ];

    fn step(self, by: isize) -> Self {
        let n = Self::CYCLE.len() as isize;
        let index = Self::CYCLE.iter().position(|s| *s == self).unwrap_or(0) as isize;
        Self::CYCLE[(index + by).rem_euclid(n) as usize]
    }

    pub fn next(self) -> Self {
        self.step(1)
    }

    pub fn previous(self) -> Self {
        self.step(-1)
    }

    pub fn label(self) -> String {
        match self {
            Self::Median(n) => format!("median({n})"),
            Self::Mean(n) => format!("mean({n})"),
            Self::Levels => "levels".into(),
            Self::Off => "off".into(),
        }
    }
}

/// How far back rebuilds are included.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Period {
    #[default]
    All,
    /// Relative to now.
    Last(i64),
    /// From a fixed instant, such as a local midnight given on the command line.
    Since(Timestamp),
}

pub const DAY: i64 = 86_400;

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
            Self::Since(at) => format!("since {}", format::time(at, "%d %b %Y")),
        }
    }

    /// Reads `all`, spans such as `12h`, `7d`, `4w`, `6m` (30-day months) and
    /// `1y`, or a local date `YYYY-MM-DD`.
    pub fn parse(text: &str) -> Option<Self> {
        if text == "all" {
            return Some(Self::All);
        }
        if let Some(midnight) = parse_date(text) {
            return Some(Self::Since(midnight));
        }
        parse_span(text).map(Self::Last)
    }

    fn admits(self, started: Timestamp, now: Timestamp) -> bool {
        match self {
            Self::All => true,
            Self::Last(span) => started >= now - span,
            Self::Since(at) => started >= at,
        }
    }
}

/// `12h`, `7d`, `4w`, `6m` (30-day months) or `1y`, in seconds.
pub fn parse_span(text: &str) -> Option<i64> {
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
    number.checked_mul(unit)
}

/// The local midnight starting `YYYY-MM-DD`.
pub fn parse_date(text: &str) -> Option<Timestamp> {
    let date = NaiveDate::parse_from_str(text, "%Y-%m-%d").ok()?;
    Some(format::local_midnight(date))
}

/// Free-text narrowing typed after `/`. Every word must occur in a rebuild's
/// description (date, weekday, month, tool, kind, outcome, activation kind,
/// revision and `lock` for runs after a `flake.lock` change); `!word`
/// excludes; `>5m` and `<30s` bound the run's own duration.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Query {
    text: String,
    include: Vec<String>,
    exclude: Vec<String>,
    longer_than: Option<u32>,
    shorter_than: Option<u32>,
}

impl Query {
    pub fn parse(text: &str) -> Self {
        let mut query = Self {
            text: text.trim().to_owned(),
            ..Self::default()
        };
        for word in text.split_whitespace() {
            let duration = |rest: &str| -> Option<u32> {
                format::parse_duration(rest).and_then(|s| u32::try_from(s).ok())
            };
            if let Some(seconds) = word.strip_prefix('>').and_then(duration) {
                query.longer_than = Some(seconds);
            } else if let Some(seconds) = word.strip_prefix('<').and_then(duration) {
                query.shorter_than = Some(seconds);
            } else if let Some(word) = word.strip_prefix('!').filter(|w| !w.is_empty()) {
                query.exclude.push(word.to_lowercase());
            } else {
                query.include.push(word.to_lowercase());
            }
        }
        query
    }

    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    fn admits(
        &self,
        rebuild: &Rebuild,
        history: &History,
        facts: &Facts,
        scratch: &mut String,
    ) -> bool {
        if self.longer_than.is_some_and(|s| rebuild.seconds <= s)
            || self.shorter_than.is_some_and(|s| rebuild.seconds >= s)
        {
            return false;
        }
        if self.include.is_empty() && self.exclude.is_empty() {
            return true;
        }
        scratch.clear();
        let _ = write!(
            scratch,
            "{} {} {} {}",
            format::local(rebuild.started).format("%a %A %d %b %B %Y %Y-%m-%d %H:%M"),
            history.tool_name(rebuild.tool),
            rebuild.kind.label(),
            rebuild.outcome().label(),
        );
        match rebuild.activation.map(|a| a.kind) {
            Some(ActivationKind::Switch) => scratch.push_str(" switch"),
            Some(ActivationKind::Boot) => scratch.push_str(" boot"),
            None => {}
        }
        if let Some(revision) = facts
            .get(rebuild.started)
            .and_then(|f| f.revision.as_deref())
        {
            scratch.push(' ');
            scratch.push_str(revision);
        }
        if facts.lock_changed(rebuild.started) {
            scratch.push_str(" lock");
        }
        scratch.make_ascii_lowercase();
        self.include.iter().all(|w| scratch.contains(w.as_str()))
            && !self.exclude.iter().any(|w| scratch.contains(w.as_str()))
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Filter {
    pub tool: Option<ToolId>,
    pub period: Period,
    /// Rebuilds started at or after this are left out.
    pub until: Option<Timestamp>,
    /// Show failed rebuilds in the timeline and table; statistics always
    /// describe successful ones.
    pub include_failed: bool,
    pub query: Query,
}

impl Filter {
    fn admits(
        &self,
        rebuild: &Rebuild,
        history: &History,
        facts: &Facts,
        now: Timestamp,
        scratch: &mut String,
    ) -> bool {
        self.tool.is_none_or(|tool| rebuild.tool == tool)
            && self.period.admits(rebuild.started, now)
            && self.until.is_none_or(|until| rebuild.started < until)
            && (self.query.is_empty() || self.query.admits(rebuild, history, facts, scratch))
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

/// Run counts over the filtered history.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Counts {
    pub attempts: usize,
    pub succeeded: usize,
    /// By [`Outcome::FAILURES`]: failed, interrupted, killed.
    pub failed: [usize; 3],
    pub failed_seconds: f64,
    pub failed_activations: usize,
    pub updates: usize,
    pub boots: usize,
}

impl Counts {
    fn add(&mut self, rebuild: &Rebuild) {
        self.attempts += 1;
        self.failed_activations += usize::from(rebuild.failed_activations);
        match rebuild.outcome() {
            Outcome::Succeeded => {
                self.succeeded += 1;
                self.updates += usize::from(rebuild.kind == Kind::Update);
                self.boots += usize::from(
                    rebuild
                        .activation
                        .is_some_and(|a| a.kind == ActivationKind::Boot),
                );
            }
            outcome => {
                let slot = Outcome::FAILURES.iter().position(|o| *o == outcome);
                self.failed[slot.unwrap_or(0)] += 1;
                self.failed_seconds += f64::from(rebuild.seconds);
            }
        }
    }

    pub fn failures(&self) -> usize {
        self.failed.iter().sum()
    }
}

/// Calendar units the history is grouped into, chosen from its span.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Granularity {
    Day,
    #[default]
    Week,
    Month,
}

impl Granularity {
    fn for_span(seconds: i64) -> Self {
        if seconds <= 21 * DAY {
            Self::Day
        } else if seconds <= 183 * DAY {
            Self::Week
        } else {
            Self::Month
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Day => "day",
            Self::Week => "week",
            Self::Month => "month",
        }
    }

    pub fn adjective(self) -> &'static str {
        match self {
            Self::Day => "Daily",
            Self::Week => "Weekly",
            Self::Month => "Monthly",
        }
    }

    fn start_of(self, date: NaiveDate) -> NaiveDate {
        match self {
            Self::Day => date,
            Self::Week => date - Days::new(u64::from(date.weekday().num_days_from_monday())),
            Self::Month => date.with_day(1).unwrap_or(date),
        }
    }

    fn after(self, start: NaiveDate) -> NaiveDate {
        match self {
            Self::Day => start + Days::new(1),
            Self::Week => start + Days::new(7),
            Self::Month => start + Months::new(1),
        }
    }

    /// A short name for a bucket starting on `start`.
    pub fn name(self, start: NaiveDate) -> String {
        match self {
            Self::Day => start.format("%d %b").to_string(),
            Self::Week => format!("W{:02}", start.iso_week().week()),
            Self::Month => start.format("%b %y").to_string(),
        }
    }
}

/// One day, week or month of rebuilds.
#[derive(Clone, Debug, PartialEq)]
pub struct Bucket {
    pub start: NaiveDate,
    pub runs: usize,
    pub failures: usize,
    /// p25, p50 and p75 of the metric over successful runs.
    pub quartiles: Option<[f64; 3]>,
    /// Seconds spent building, activating and on failed runs.
    pub build_seconds: f64,
    pub activation_seconds: f64,
    pub failed_seconds: f64,
}

impl Bucket {
    fn new(start: NaiveDate) -> Self {
        Self {
            start,
            runs: 0,
            failures: 0,
            quartiles: None,
            build_seconds: 0.0,
            activation_seconds: 0.0,
            failed_seconds: 0.0,
        }
    }

    pub fn spent(&self) -> f64 {
        self.build_seconds + self.activation_seconds + self.failed_seconds
    }
}

/// How build time relates to the number of derivations Nix had to build.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DerivationModel {
    pub samples: usize,
    /// Spearman rank correlation.
    pub rho: f64,
    /// Theil–Sen slope.
    pub seconds_per_derivation: f64,
}

const DERIVATION_MIN_SAMPLES: usize = 8;

/// Typical build time for the first build after a `flake.lock` change
/// against all other builds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LockEffect {
    pub after_update: Summary,
    pub otherwise: Summary,
}

/// Everything that depends on the chosen metric.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MetricView {
    /// The metric for each row; `None` for failures and missing activations.
    pub values: Vec<Option<f64>>,
    pub outliers: Vec<Option<Outlier>>,
    pub outlier_count: usize,
    pub spread: Option<Spread>,
    pub trend: Option<Trend>,
    /// Median of the latest runs against the runs before them.
    pub recent: Option<(f64, usize)>,
    /// Stretches of stable duration; `start` and `end` are row positions.
    pub levels: Vec<Level>,
    pub buckets: Vec<Bucket>,
    /// The latest row with a value, and the value.
    pub last: Option<(usize, f64)>,
    /// Row positions of outliers, ascending, for drawing markers in a window.
    pub outlier_positions: Vec<usize>,
}

#[derive(Debug, Default)]
pub struct Analysis {
    /// History indices shown in the timeline, oldest first.
    pub rows: Vec<u32>,
    /// History indices the filter admits, failures included.
    pub admitted: Vec<u32>,
    pub counts: Counts,
    pub summaries: [Option<Summary>; 3],
    /// Present metric values over successful rows, ascending.
    pub sorted: [Vec<f64>; 3],
    pub median_ci: [Option<(f64, f64)>; 3],
    pub tools: Vec<ToolSummary>,
    pub granularity: Granularity,
    /// Row positions of the first successful run after a `flake.lock` change.
    pub lock_changes: Vec<usize>,
    /// Row positions of failed runs, when they are shown.
    pub failure_positions: Vec<usize>,
    pub derivations: Option<DerivationModel>,
    pub lock_effect: Option<LockEffect>,
    smoother: Smoother,
    views: [OnceCell<MetricView>; 3],
    smoothed: [OnceCell<Vec<Option<f64>>>; 3],
}

/// Runs compared by [`MetricView::recent`] on each side.
const RECENT_WINDOW: usize = 10;

impl Analysis {
    pub fn new(
        history: &History,
        filter: &Filter,
        facts: &Facts,
        smoother: Smoother,
        now: Timestamp,
    ) -> Self {
        let mut analysis = Self {
            smoother,
            ..Self::default()
        };
        let mut per_metric: [Vec<f64>; 3] = Default::default();
        let mut tools: Vec<ToolAccumulator> = Vec::new();
        let mut scratch = String::new();
        for (index, rebuild) in history.rebuilds.iter().enumerate() {
            if !filter.admits(rebuild, history, facts, now, &mut scratch) {
                continue;
            }
            analysis.admitted.push(index as u32);
            analysis.counts.add(rebuild);
            accumulator(&mut tools, rebuild.tool).add(rebuild);
            if rebuild.succeeded() {
                for (values, metric) in per_metric.iter_mut().zip(Metric::ALL) {
                    values.extend(metric.value(rebuild));
                }
            }
            if rebuild.succeeded() || filter.include_failed {
                if !rebuild.succeeded() {
                    analysis.failure_positions.push(analysis.rows.len());
                }
                analysis.rows.push(index as u32);
            }
        }
        analysis.sorted = per_metric.map(stats::sorted);
        for metric in Metric::ALL {
            let sorted = &analysis.sorted[metric.index()];
            analysis.summaries[metric.index()] = Summary::of_sorted(sorted);
            analysis.median_ci[metric.index()] = stats::median_ci95(sorted);
        }
        tools.sort_by_key(|t| t.tool);
        analysis.tools = tools.into_iter().map(ToolAccumulator::finish).collect();
        if let (Some(&first), Some(&last)) = (analysis.admitted.first(), analysis.admitted.last()) {
            let span =
                history.rebuilds[last as usize].started - history.rebuilds[first as usize].started;
            analysis.granularity = Granularity::for_span(span);
        }
        if !facts.is_empty() {
            analysis.add_log_findings(history, facts);
        }
        analysis
    }

    fn add_log_findings(&mut self, history: &History, facts: &Facts) {
        let mut pairs: Vec<(f64, f64)> = Vec::new();
        let (mut after_update, mut otherwise) = (Vec::new(), Vec::new());
        for (position, &index) in self.rows.iter().enumerate() {
            let rebuild = &history.rebuilds[index as usize];
            if facts.lock_changed(rebuild.started) {
                self.lock_changes.push(position);
            }
            let (Some(build), Some(found)) = (rebuild.build_seconds(), facts.get(rebuild.started))
            else {
                continue;
            };
            if !rebuild.succeeded() {
                continue;
            }
            if let Some(derivations) = found.derivations {
                pairs.push((f64::from(derivations), f64::from(build)));
            }
            if found.lock.is_some() {
                if facts.lock_changed(rebuild.started) {
                    after_update.push(f64::from(build));
                } else {
                    otherwise.push(f64::from(build));
                }
            }
        }
        if pairs.len() >= DERIVATION_MIN_SAMPLES {
            let (x, y): (Vec<f64>, Vec<f64>) = pairs.iter().copied().unzip();
            if let (Some(rho), Some(slope)) = (stats::spearman(&x, &y), stats::theil_sen(&pairs)) {
                self.derivations = Some(DerivationModel {
                    samples: pairs.len(),
                    rho,
                    seconds_per_derivation: slope,
                });
            }
        }
        if after_update.len() >= 2 && otherwise.len() >= 3 {
            self.lock_effect = Some(LockEffect {
                after_update: Summary::of(after_update).expect("non-empty"),
                otherwise: Summary::of(otherwise).expect("non-empty"),
            });
        }
    }

    pub fn summary(&self, metric: Metric) -> Option<&Summary> {
        self.summaries[metric.index()].as_ref()
    }

    pub fn successful(&self) -> usize {
        self.counts.succeeded
    }

    /// Position of a history index among the rows.
    pub fn position(&self, index: u32) -> Option<usize> {
        self.rows.binary_search(&index).ok()
    }

    /// The metric's view, computed on first use.
    pub fn view(&self, history: &History, metric: Metric) -> &MetricView {
        self.views[metric.index()].get_or_init(|| MetricView::new(self, history, metric))
    }

    pub fn smoother(&self) -> Smoother {
        self.smoother
    }

    /// Changing the smoother keeps every other result.
    pub fn set_smoother(&mut self, smoother: Smoother) {
        if smoother != self.smoother {
            self.smoother = smoother;
            self.smoothed = Default::default();
        }
    }

    /// The smoothed line for `metric`, one entry per row; empty when off.
    pub fn smoothed(&self, history: &History, metric: Metric) -> &[Option<f64>] {
        self.smoothed[metric.index()].get_or_init(|| {
            let view = self.view(history, metric);
            match self.smoother {
                Smoother::Median(window) => stats::rolling_median(&view.values, window),
                Smoother::Mean(window) => stats::rolling_mean(&view.values, window),
                Smoother::Levels if view.levels.len() > 1 => {
                    let mut line = vec![None; view.values.len()];
                    for level in &view.levels {
                        line[level.start..level.end].fill(Some(level.median));
                    }
                    line
                }
                Smoother::Levels | Smoother::Off => Vec::new(),
            }
        })
    }
}

impl MetricView {
    fn new(analysis: &Analysis, history: &History, metric: Metric) -> Self {
        let rebuild = |index: u32| &history.rebuilds[index as usize];
        let values: Vec<Option<f64>> = analysis
            .rows
            .iter()
            .map(|&i| metric.value(rebuild(i)))
            .collect();
        let spread = Spread::of_sorted(&analysis.sorted[metric.index()]);
        let outliers: Vec<Option<Outlier>> = match spread {
            Some(spread) => values
                .iter()
                .map(|v| v.and_then(|v| spread.classify(v)))
                .collect(),
            None => vec![None; values.len()],
        };
        let (positions, present): (Vec<usize>, Vec<f64>) = values
            .iter()
            .enumerate()
            .filter_map(|(p, v)| Some((p, (*v)?)))
            .unzip();
        let points: Vec<(i64, f64)> = positions
            .iter()
            .zip(&present)
            .map(|(&p, &v)| (rebuild(analysis.rows[p]).started, v))
            .collect();
        let levels = stats::levels(&present)
            .into_iter()
            .map(|level| Level {
                start: positions[level.start],
                end: positions[level.end - 1] + 1,
                median: level.median,
            })
            .collect();
        let outlier_positions: Vec<usize> = outliers
            .iter()
            .enumerate()
            .filter_map(|(p, o)| o.map(|_| p))
            .collect();
        Self {
            outlier_count: outlier_positions.len(),
            outlier_positions,
            trend: stats::trend(&points),
            recent: stats::recent_change(&present, RECENT_WINDOW),
            buckets: buckets(history, &analysis.admitted, analysis.granularity, metric),
            last: positions.last().copied().zip(present.last().copied()),
            levels,
            spread,
            outliers,
            values,
        }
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

/// Calendar buckets from the first to the last admitted run, including
/// empty ones, so gaps read as gaps.
fn buckets(
    history: &History,
    admitted: &[u32],
    granularity: Granularity,
    metric: Metric,
) -> Vec<Bucket> {
    let mut out: Vec<Bucket> = Vec::new();
    let mut values: Vec<f64> = Vec::new();
    // Runs are chronological, so the local calendar is consulted once per bucket.
    let mut current_end: Option<Timestamp> = None;
    let finish = |out: &mut Vec<Bucket>, values: &mut Vec<f64>| {
        if let Some(bucket) = out.last_mut() {
            let sorted = stats::sorted(values.drain(..));
            bucket.quartiles = (!sorted.is_empty())
                .then(|| [0.25, 0.5, 0.75].map(|q| stats::percentile(&sorted, q)));
        }
    };
    for &index in admitted {
        let rebuild = &history.rebuilds[index as usize];
        if current_end.is_none_or(|end| rebuild.started >= end) {
            finish(&mut out, &mut values);
            let start = granularity.start_of(format::local(rebuild.started).date_naive());
            if let Some(previous) = out.last().map(|b| b.start) {
                let mut gap = granularity.after(previous);
                while gap < start {
                    out.push(Bucket::new(gap));
                    gap = granularity.after(gap);
                }
            }
            out.push(Bucket::new(start));
            current_end = Some(format::local_midnight(granularity.after(start)));
        }
        let Some(bucket) = out.last_mut() else {
            continue;
        };
        bucket.runs += 1;
        if rebuild.succeeded() {
            bucket.build_seconds += f64::from(rebuild.seconds);
            bucket.activation_seconds += rebuild.activation.map_or(0.0, |a| f64::from(a.seconds));
            values.extend(metric.value(rebuild));
        } else {
            bucket.failures += 1;
            bucket.failed_seconds += f64::from(rebuild.seconds);
        }
    }
    finish(&mut out, &mut values);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        fixtures::{SAMPLE, at},
        logs::LogFacts,
    };

    fn analyse(filter: &Filter) -> (History, Analysis) {
        let history = History::parse(SAMPLE);
        let analysis = Analysis::new(
            &history,
            filter,
            &Facts::default(),
            Smoother::Mean(2),
            at("2026-11-05T00:00:00Z"),
        );
        (history, analysis)
    }

    fn daily(days: u32, seconds: impl Fn(u32) -> u32) -> String {
        let mut text = String::new();
        for day in 1..=days {
            let date = NaiveDate::from_ymd_opt(2026, 10, 1).unwrap() + Days::new(u64::from(day));
            text += &format!("{date}T10:00:00Z,build,{},0\n", seconds(day));
        }
        text
    }

    #[test]
    fn summarizes_successful_rebuilds_per_metric() {
        let (history, analysis) = analyse(&Filter::default());
        assert_eq!(analysis.rows.len(), 3);
        assert_eq!(analysis.summary(Metric::Build).unwrap().p50, 90.0);
        assert_eq!(analysis.summary(Metric::Activation).unwrap().count, 2);
        assert_eq!(analysis.summary(Metric::Total).unwrap().max, 744.0);
        assert_eq!(
            (analysis.counts.attempts, analysis.counts.failures()),
            (4, 1)
        );
        assert_eq!(analysis.counts.failed_seconds, 5.0);
        assert_eq!(analysis.smoothed(&history, Metric::Build)[2], Some(67.5));
        assert_eq!(analysis.median_ci[0], None);
    }

    #[test]
    fn views_are_computed_once_and_smoothing_changes_alone() {
        let (history, mut analysis) = analyse(&Filter::default());
        let first: *const MetricView = analysis.view(&history, Metric::Build);
        let again: *const MetricView = analysis.view(&history, Metric::Build);
        assert_eq!(first, again);
        analysis.set_smoother(Smoother::Median(3));
        let after: *const MetricView = analysis.view(&history, Metric::Build);
        assert_eq!(first, after);
        assert_eq!(analysis.smoothed(&history, Metric::Build)[2], Some(90.0));
        analysis.set_smoother(Smoother::Off);
        assert!(analysis.smoothed(&history, Metric::Build).is_empty());
        assert_eq!(
            Smoother::CYCLE
                .iter()
                .map(|s| s.next().previous())
                .collect::<Vec<_>>(),
            Smoother::CYCLE
        );
    }

    #[test]
    fn filters_by_tool_period_failure_and_dates() {
        let history = History::parse(SAMPLE);
        let filter = Filter {
            tool: history.tool_named("nh"),
            ..Filter::default()
        };
        assert_eq!(analyse(&filter).1.rows.len(), 1);
        let filter = Filter {
            period: Period::Last(DAY * 2),
            include_failed: true,
            ..Filter::default()
        };
        assert_eq!(analyse(&filter).1.rows.len(), 2);
        let filter = Filter {
            include_failed: true,
            ..Filter::default()
        };
        let (history, analysis) = analyse(&filter);
        assert_eq!(analysis.rows.len(), 4);
        let view = analysis.view(&history, Metric::Activation);
        assert_eq!(view.values.iter().flatten().count(), 2);
        let filter = Filter {
            period: Period::Since(at("2026-11-03T00:00:00Z")),
            until: Some(at("2026-11-04T00:00:00Z")),
            ..Filter::default()
        };
        assert_eq!(analyse(&filter).1.rows.len(), 1);
    }

    #[test]
    fn queries_match_descriptions_and_durations() {
        let history = History::parse(SAMPLE);
        let rows = |text: &str| {
            let filter = Filter {
                include_failed: true,
                query: Query::parse(text),
                ..Filter::default()
            };
            let analysis = Analysis::new(
                &history,
                &filter,
                &Facts::default(),
                Smoother::Off,
                at("2026-11-05T00:00:00Z"),
            );
            analysis
                .rows
                .iter()
                .map(|&i| history.rebuilds[i as usize].seconds)
                .collect::<Vec<_>>()
        };
        assert_eq!(rows("nh"), [90]);
        assert_eq!(rows("NH"), [90]);
        assert_eq!(rows("!nh"), [622, 5, 45]);
        assert_eq!(rows("failed"), [5]);
        assert_eq!(rows("nov switch"), [622, 90]);
        assert_eq!(rows(">1m"), [622, 90]);
        assert_eq!(rows("<1m pinned"), [5, 45]);
        assert_eq!(rows("2026-11-03"), [45]);
        assert_eq!(rows("december"), Vec::<u32>::new());
        assert!(Query::parse("  ").is_empty());
        assert_eq!(Query::parse(" nh  >5m ").text(), "nh  >5m");
    }

    #[test]
    fn per_tool_breakdown_and_calendar_buckets() {
        let (history, analysis) = analyse(&Filter::default());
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
        assert_eq!(analysis.granularity, Granularity::Day);
        let buckets = &analysis.view(&history, Metric::Build).buckets;
        assert_eq!(buckets.iter().map(|b| b.runs).sum::<usize>(), 4);
        assert_eq!(buckets.iter().map(|b| b.failures).sum::<usize>(), 1);
        let spent: f64 = buckets.iter().map(Bucket::spent).sum();
        assert_eq!(spent, 622.0 + 122.0 + 5.0 + 45.0 + 90.0 + 20.0);
        // Consecutive days, so no gaps beyond the ones between runs.
        assert!(
            buckets
                .windows(2)
                .all(|w| w[1].start == w[0].start + Days::new(1))
        );
    }

    #[test]
    fn weeks_and_months_cover_gaps() {
        let text = "2026-09-01T10:00:00Z,build,60,0\n2026-11-20T10:00:00Z,build,90,0\n";
        let history = History::parse(text);
        let analysis = Analysis::new(
            &history,
            &Filter::default(),
            &Facts::default(),
            Smoother::Off,
            0,
        );
        assert_eq!(analysis.granularity, Granularity::Week);
        let buckets = &analysis.view(&history, Metric::Build).buckets;
        assert!(buckets.len() >= 11, "{}", buckets.len());
        assert_eq!(buckets.first().unwrap().quartiles, Some([60.0; 3]));
        assert!(buckets[1].quartiles.is_none());
        let text = "2025-09-01T10:00:00Z,build,60,0\n2026-11-20T10:00:00Z,build,90,0\n";
        let history = History::parse(text);
        let analysis = Analysis::new(
            &history,
            &Filter::default(),
            &Facts::default(),
            Smoother::Off,
            0,
        );
        assert_eq!(analysis.granularity, Granularity::Month);
        let buckets = &analysis.view(&history, Metric::Build).buckets;
        assert_eq!(buckets.len(), 15);
        assert_eq!(Granularity::Month.name(buckets[0].start), "Sep 25");
    }

    #[test]
    fn flags_outliers_and_levels_among_many_rebuilds() {
        // Deterministic noise of about ±15% around a minute.
        let noise = |day: u32| day * 37 % 23;
        let text = daily(20, |day| if day == 13 { 4000 } else { 60 + noise(day) });
        let history = History::parse(&text);
        let analysis = Analysis::new(
            &history,
            &Filter::default(),
            &Facts::default(),
            Smoother::Levels,
            at("2026-12-01T00:00:00Z"),
        );
        let view = analysis.view(&history, Metric::Build);
        assert_eq!(view.outlier_count, 1);
        assert!(view.outliers[12].is_some());
        // Twenty days are too few for a monthly trend.
        assert!(view.trend.is_none());
        assert!(view.recent.is_some());
        assert_eq!(view.levels.len(), 1);
        assert!(analysis.smoothed(&history, Metric::Build).is_empty());
        assert_eq!(view.last, Some((19, 64.0)));

        let text = daily(40, |day| {
            if day > 20 {
                600 + 8 * noise(day)
            } else {
                60 + noise(day)
            }
        });
        let history = History::parse(&text);
        let analysis = Analysis::new(
            &history,
            &Filter::default(),
            &Facts::default(),
            Smoother::Levels,
            0,
        );
        let view = analysis.view(&history, Metric::Build);
        assert_eq!(view.levels.len(), 2, "{:?}", view.levels);
        assert_eq!((view.levels[1].start, view.levels[1].end), (20, 40));
        let line = analysis.smoothed(&history, Metric::Build);
        assert_eq!(
            (line[0], line[39]),
            (Some(view.levels[0].median), Some(view.levels[1].median))
        );
    }

    #[test]
    fn log_findings_relate_derivations_and_lock_updates_to_build_time() {
        let text = daily(12, |day| 30 + day * 10);
        let history = History::parse(&text);
        let mut facts = Facts::default();
        for (i, rebuild) in history.rebuilds.iter().enumerate() {
            facts.insert(
                rebuild.started,
                LogFacts {
                    derivations: Some(rebuild.seconds / 10),
                    lock: Some(if i < 6 { "a" } else { "b" }.into()),
                    revision: Some(format!("abc{i:02}def").into()),
                    ..LogFacts::default()
                },
            );
        }
        facts.derive(&history);
        let analysis = Analysis::new(&history, &Filter::default(), &facts, Smoother::Off, 0);
        let model = analysis.derivations.unwrap();
        assert_eq!(model.samples, 12);
        assert!((model.rho - 1.0).abs() < 1e-9);
        assert!(
            (model.seconds_per_derivation - 10.0).abs() < 1.5,
            "{model:?}"
        );
        assert_eq!(analysis.lock_changes, [6]);
        assert!(analysis.lock_effect.is_none());
        let filter = Filter {
            query: Query::parse("abc03"),
            ..Filter::default()
        };
        assert_eq!(
            Analysis::new(&history, &filter, &facts, Smoother::Off, 0)
                .rows
                .len(),
            1
        );
        let filter = Filter {
            query: Query::parse("lock"),
            ..Filter::default()
        };
        assert_eq!(
            Analysis::new(&history, &filter, &facts, Smoother::Off, 0).rows,
            [6]
        );
    }

    #[test]
    fn periods_cycle_and_parse() {
        assert_eq!(Period::All.next(), Period::Last(7 * DAY));
        assert_eq!(Period::Last(365 * DAY).next(), Period::All);
        assert_eq!(Period::Last(3 * DAY).next(), Period::All);
        assert_eq!(Period::Since(5).next(), Period::All);
        assert_eq!(Period::parse("4w"), Some(Period::Last(28 * DAY)));
        assert_eq!(Period::parse("12h"), Some(Period::Last(12 * 3600)));
        assert_eq!(Period::parse("all"), Some(Period::All));
        assert!(matches!(
            Period::parse("2026-11-01"),
            Some(Period::Since(_))
        ));
        assert_eq!(Period::parse("2026-13-01"), None);
        assert_eq!(Period::parse("0d"), None);
        assert_eq!(Period::parse("7"), None);
        assert_eq!(Period::parse("d"), None);
        assert_eq!(Period::Last(30 * DAY).label(), "last 30d");
    }
}

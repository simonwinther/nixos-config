//! Plain-text and JSON reports for pipes, logs and scripts.

use crate::{
    analysis::{Analysis, DAY, Filter, Metric, Period, Smoother},
    compare::{self, Versus},
    format,
    history::{History, Kind, Outcome, Timestamp},
    logs::Facts,
    stats::{Direction, Summary},
};
use std::fmt::Write;

pub struct Style {
    pub color: bool,
    pub width: usize,
}

impl Style {
    fn paint(&self, code: &str, text: &str) -> String {
        if self.color {
            format!("\x1b[{code}m{text}\x1b[0m")
        } else {
            text.to_owned()
        }
    }

    fn dim(&self, text: &str) -> String {
        self.paint("2", text)
    }
}

/// What a report covers.
pub struct Scope<'a> {
    pub history: &'a History,
    pub filter: &'a Filter,
    pub facts: &'a Facts,
    pub metric: Metric,
    /// List only the latest rows.
    pub last: Option<usize>,
    pub now: Timestamp,
}

impl Scope<'_> {
    fn analysis(&self) -> Analysis {
        Analysis::new(
            self.history,
            self.filter,
            self.facts,
            Smoother::Mean(5),
            self.now,
        )
    }
}

const DATE_WIDTH: usize = 18;
const DURATION_WIDTH: usize = 9;
const TOOL_WIDTH: usize = 8;
/// Outliers listed by name before the rest are only counted.
const LISTED_OUTLIERS: usize = 5;

pub fn render(scope: &Scope, style: &Style) -> String {
    let history = scope.history;
    let filter = scope.filter;
    let analysis = scope.analysis();
    // Rows always show build and activation; summaries follow the metric.
    let metric = scope.metric;
    let view = analysis.view(history, metric);
    let mut out = String::new();
    let builds = analysis
        .rows
        .iter()
        .map(|&i| &history.rebuilds[i as usize])
        .filter(|r| r.succeeded() && r.kind == Kind::Build)
        .count();
    let mut scope_words = Vec::new();
    if let Some(tool) = filter.tool {
        scope_words.push(history.tool_name(tool).to_owned());
    }
    if filter.period != Period::All {
        scope_words.push(filter.period.label());
    }
    if let Some(until) = filter.until {
        scope_words.push(format!("before {}", format::time(until, "%d %b %Y")));
    }
    if !filter.query.is_empty() {
        scope_words.push(format!("matching {:?}", filter.query.text()));
    }
    let scope_text = if scope_words.is_empty() {
        String::new()
    } else {
        format!(" ({})", scope_words.join(", "))
    };
    let _ = writeln!(
        out,
        "{}{}",
        style.paint("1", "NixOS build times"),
        style.dim(&format!(
            "  ·  {} successful build{}{scope_text}, oldest first",
            builds,
            if builds == 1 { "" } else { "s" }
        ))
    );
    out.push('\n');

    let longest = analysis
        .rows
        .iter()
        .map(|&i| f64::from(history.rebuilds[i as usize].seconds))
        .fold(1.0, f64::max);
    let bar_width = style
        .width
        .saturating_sub(DATE_WIDTH + 2 * DURATION_WIDTH + TOOL_WIDTH + 6)
        .clamp(10, 60);
    let _ = writeln!(
        out,
        "{}",
        style.dim(&format!(
            "{:DATE_WIDTH$} {:bar_width$}  {:>DURATION_WIDTH$} {:>DURATION_WIDTH$}  tool",
            "", "", "build", "activate"
        ))
    );
    let first = scope
        .last
        .map_or(0, |last| analysis.rows.len().saturating_sub(last));
    if first > 0 {
        let _ = writeln!(
            out,
            "{}",
            style.dim(&format!(
                "… {first} earlier rebuild{}",
                if first == 1 { "" } else { "s" }
            ))
        );
    }
    let date = format::Pattern::new("%a %d %b  %H:%M");
    for (position, &index) in analysis.rows.iter().enumerate().skip(first) {
        let rebuild = &history.rebuilds[index as usize];
        let seconds = f64::from(rebuild.seconds);
        let padded = format!("{:bar_width$}", format::bar(seconds, longest, bar_width));
        let bar = if !rebuild.succeeded() {
            style.paint("31", &padded)
        } else {
            match view.outliers[position].map(|o| o.direction) {
                Some(Direction::Slow) => style.paint("31", &padded),
                _ => style.paint("32", &padded),
            }
        };
        let build = format::duration(seconds);
        let mut tool = match rebuild.kind {
            Kind::Build => history.tool_name(rebuild.tool).to_owned(),
            Kind::Update => format!("{} update", history.tool_name(rebuild.tool)),
        };
        if !rebuild.succeeded() {
            tool += &format!(" {} (exit {})", rebuild.outcome().label(), rebuild.exit);
        } else if scope.facts.lock_changed(rebuild.started) {
            tool += " · lock updated";
        }
        let activation = match rebuild.activation {
            Some(a) => format::duration(f64::from(a.seconds)),
            None => style.dim("—"),
        };
        // Width padding must not count escape codes.
        let visible = if rebuild.activation.is_some() {
            activation.chars().count()
        } else {
            1
        };
        let activation = format!(
            "{}{activation}",
            " ".repeat(DURATION_WIDTH.saturating_sub(visible))
        );
        let _ = writeln!(
            out,
            "{} {bar}  {build:>DURATION_WIDTH$} {activation}  {}",
            style.dim(&format!(
                "{:DATE_WIDTH$}",
                date.local(rebuild.started).to_string()
            )),
            style.dim(&tool),
        );
    }
    out.push('\n');

    let item = |label: &str, value: String| format!("{}{value}", style.dim(&format!("{label} ")));
    let separator = style.dim(" · ");
    // Build summaries keep their plain labels; others name their metric.
    let prefix = match metric {
        Metric::Build => String::new(),
        other => format!("{} ", other.label()),
    };
    if let Some(summary) = analysis.summary(metric) {
        let mut median = format::duration(summary.p50);
        if let Some((low, high)) = analysis.median_ci[metric.index()] {
            median += &style.dim(&format!(
                " (95% CI {}–{})",
                format::duration(low),
                format::duration(high)
            ));
        }
        let mut parts = vec![
            item(&format!("{prefix}median"), median),
            item("p90", format::duration(summary.p90)),
            item("fastest", format::duration(summary.min)),
            item("slowest", format::duration(summary.max)),
        ];
        if let Some((_, last)) = view.last {
            parts.push(item("last", format::duration(last)));
        }
        let _ = writeln!(out, "{}", parts.join(&separator));
    }
    if let (Metric::Build, Some(activation)) = (metric, analysis.summary(Metric::Activation)) {
        let mut parts = vec![item("activation median", format::duration(activation.p50))];
        if let Some(share) = activation_share(history, &analysis) {
            parts.push(style.dim(&format!(
                "{:.0}% of build and activation time",
                share * 100.0
            )));
        }
        let _ = writeln!(out, "{}", parts.join(&separator));
    }
    let mut trend_parts = Vec::new();
    if let Some(trend) = view.trend {
        trend_parts.push(item(
            &format!("{prefix}trend"),
            format::trend(trend.per_30_days),
        ));
    }
    if let Some((change, window)) = view.recent {
        trend_parts.push(item(
            &format!("last {window} vs previous {window}"),
            format::change(change),
        ));
    }
    if let [.., before, last] = view.levels.as_slice() {
        let when = format::time(
            history.rebuilds[analysis.rows[last.start] as usize].started,
            "%d %b",
        );
        trend_parts.push(item(
            &format!("level shift on {when}"),
            format!(
                "{} → {}",
                format::duration(before.median),
                format::duration(last.median)
            ),
        ));
    }
    if !trend_parts.is_empty() {
        let _ = writeln!(out, "{}", trend_parts.join(&separator));
    }
    if let Ok(comparison) = compare::compare(
        history,
        &analysis,
        Versus::Recent(30 * DAY),
        None,
        scope.now,
    ) && comparison.contrast(metric).test.is_some()
    {
        let _ = writeln!(out, "{}", comparison.verdict(metric));
    }
    if analysis.tools.len() > 1 {
        let tools: Vec<String> = analysis
            .tools
            .iter()
            .filter_map(|tool| {
                let build = tool.build.as_ref()?;
                Some(format!(
                    "{} {}, median {}",
                    history.tool_name(tool.tool),
                    format::count(build.count, "build"),
                    format::duration(build.p50)
                ))
            })
            .collect();
        let _ = writeln!(out, "{}{}", style.dim("by tool: "), tools.join(&separator));
    }
    if let Some(effect) = analysis.lock_effect {
        let _ = writeln!(
            out,
            "{}{} after a flake.lock update vs {} otherwise",
            style.dim("lock updates: "),
            format::duration(effect.after_update.p50),
            format::duration(effect.otherwise.p50)
        );
    }
    if let Some(model) = analysis.derivations {
        let _ = writeln!(
            out,
            "{}≈ {:.1}s per derivation built (ρ {:.2}, {} builds)",
            style.dim("derivations: "),
            model.seconds_per_derivation,
            model.rho,
            model.samples
        );
    }
    let counts = &analysis.counts;
    if counts.failures() > 0 {
        let mut text = format!(
            "failed: {} of {} rebuilds, {} spent",
            counts.failures(),
            counts.attempts,
            format::duration(counts.failed_seconds)
        );
        let kinds: Vec<String> = Outcome::FAILURES[1..]
            .iter()
            .zip(&counts.failed[1..])
            .filter(|(_, n)| **n > 0)
            .map(|(kind, n)| format!("{n} {}", kind.label()))
            .collect();
        if !kinds.is_empty() {
            text += &format!(" ({})", kinds.join(", "));
        }
        let _ = writeln!(out, "{}", style.paint("31", &text));
    }
    let outliers: Vec<String> = view
        .outliers
        .iter()
        .enumerate()
        .filter_map(|(position, outlier)| {
            let outlier = outlier.as_ref()?;
            let rebuild = &history.rebuilds[analysis.rows[position] as usize];
            Some(format!(
                "{} {} ({})",
                format::time(rebuild.started, "%a %d %b %H:%M"),
                format::optional_duration(view.values[position]),
                match outlier.direction {
                    Direction::Slow => "slow",
                    Direction::Fast => "fast",
                }
            ))
        })
        .collect();
    if !outliers.is_empty() {
        let mut listed = outliers[..outliers.len().min(LISTED_OUTLIERS)].join(", ");
        if outliers.len() > LISTED_OUTLIERS {
            let _ = write!(listed, " and {} more", outliers.len() - LISTED_OUTLIERS);
        }
        let _ = writeln!(out, "{}{listed}", style.dim(&format!("{prefix}outliers: ")));
    }
    let diagnostics = &history.diagnostics;
    if diagnostics.malformed > 0 {
        let lines: Vec<String> = diagnostics
            .malformed_lines
            .iter()
            .map(u32::to_string)
            .collect();
        let _ = writeln!(
            out,
            "{}",
            style.dim(&format!(
                "skipped {} malformed line(s): {}",
                diagnostics.malformed,
                lines.join(", ")
            ))
        );
    }
    out
}

/// Share of paired build-plus-activation time spent activating.
fn activation_share(history: &History, analysis: &Analysis) -> Option<f64> {
    let (build, activation) = analysis
        .rows
        .iter()
        .map(|&i| &history.rebuilds[i as usize])
        .filter(|r| r.succeeded())
        .filter_map(|r| {
            Some((
                f64::from(r.build_seconds()?),
                f64::from(r.activation?.seconds),
            ))
        })
        .fold((0.0, 0.0), |(b, a), (build, activation)| {
            (b + build, a + activation)
        });
    (build + activation > 0.0).then(|| activation / (build + activation))
}

/// A tiny JSON writer; the output has a fixed shape, so a serializer
/// dependency would add nothing.
struct Json {
    out: String,
    /// For each open container, whether the next item is its first.
    first: Vec<bool>,
}

impl Json {
    fn new() -> Self {
        Self {
            out: String::new(),
            first: Vec::new(),
        }
    }

    fn comma(&mut self) {
        if let Some(first) = self.first.last_mut() {
            if !*first {
                self.out.push(',');
            }
            *first = false;
        }
    }

    fn begin(&mut self, bracket: char) {
        self.out.push(bracket);
        self.first.push(true);
    }

    fn end(&mut self, bracket: char) {
        self.first.pop();
        self.out.push(bracket);
    }

    fn key(&mut self, key: &str) {
        self.comma();
        string(&mut self.out, key);
        self.out.push(':');
    }

    fn field(&mut self, key: &str, value: impl JsonValue) {
        self.key(key);
        value.write(&mut self.out);
    }

    fn object(&mut self, key: &str, body: impl FnOnce(&mut Self)) {
        self.key(key);
        self.begin('{');
        body(self);
        self.end('}');
    }

    fn array(&mut self, key: &str, body: impl FnOnce(&mut Self)) {
        self.key(key);
        self.begin('[');
        body(self);
        self.end(']');
    }

    /// An object as the next array element.
    fn element(&mut self, body: impl FnOnce(&mut Self)) {
        self.comma();
        self.begin('{');
        body(self);
        self.end('}');
    }

    /// A plain value as the next array element.
    fn item(&mut self, value: impl JsonValue) {
        self.comma();
        value.write(&mut self.out);
    }
}

fn string(out: &mut String, text: &str) {
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

trait JsonValue {
    fn write(self, out: &mut String);
}

impl JsonValue for &str {
    fn write(self, out: &mut String) {
        string(out, self);
    }
}

impl JsonValue for f64 {
    fn write(self, out: &mut String) {
        if self.is_finite() {
            // Durations need no more than millisecond precision.
            let rounded = (self * 1000.0).round() / 1000.0;
            let _ = write!(out, "{rounded}");
        } else {
            out.push_str("null");
        }
    }
}

impl JsonValue for usize {
    fn write(self, out: &mut String) {
        let _ = write!(out, "{self}");
    }
}

impl JsonValue for i64 {
    fn write(self, out: &mut String) {
        let _ = write!(out, "{self}");
    }
}

impl JsonValue for bool {
    fn write(self, out: &mut String) {
        out.push_str(if self { "true" } else { "false" });
    }
}

impl<T: JsonValue> JsonValue for Option<T> {
    fn write(self, out: &mut String) {
        match self {
            Some(value) => value.write(out),
            None => out.push_str("null"),
        }
    }
}

fn utc(pattern: &format::Pattern, started: Timestamp) -> String {
    pattern.utc(started).to_string()
}

fn summary_fields(json: &mut Json, summary: Option<&Summary>) {
    let Some(s) = summary else {
        json.field("count", 0usize);
        return;
    };
    json.field("count", s.count);
    for (key, value) in [
        ("sum", s.sum),
        ("mean", s.mean),
        ("stddev", s.stddev),
        ("min", s.min),
        ("p05", s.p05),
        ("p25", s.p25),
        ("p50", s.p50),
        ("p75", s.p75),
        ("p90", s.p90),
        ("p95", s.p95),
        ("max", s.max),
    ] {
        json.field(key, value);
    }
}

pub fn render_json(scope: &Scope, path: &str) -> String {
    let history = scope.history;
    let stamp = format::Pattern::new("%Y-%m-%dT%H:%M:%SZ");
    let utc = |started: Timestamp| utc(&stamp, started);
    let analysis = scope.analysis();
    let mut json = Json::new();
    json.begin('{');
    json.field("file", path);
    json.object("filter", |json| {
        json.field("tool", scope.filter.tool.map(|t| history.tool_name(t)));
        json.field("period", scope.filter.period.label().as_str());
        json.field("query", scope.filter.query.text());
        json.field("include_failed", scope.filter.include_failed);
    });
    let counts = &analysis.counts;
    json.object("counts", |json| {
        json.field("attempts", counts.attempts);
        json.field("succeeded", counts.succeeded);
        for (kind, count) in Outcome::FAILURES.iter().zip(counts.failed) {
            json.field(kind.label(), count);
        }
        json.field("failed_seconds", counts.failed_seconds);
        json.field("updates", counts.updates);
    });
    json.object("metrics", |json| {
        for metric in Metric::ALL {
            let view = analysis.view(history, metric);
            json.object(metric.label(), |json| {
                summary_fields(json, analysis.summary(metric));
                json.array("median_ci95", |json| {
                    if let Some((low, high)) = analysis.median_ci[metric.index()] {
                        json.item(low);
                        json.item(high);
                    }
                });
                json.field("trend_per_30_days", view.trend.map(|t| t.per_30_days));
                json.field("outliers", view.outlier_count);
                json.array("levels", |json| {
                    let started = |p: usize| history.rebuilds[analysis.rows[p] as usize].started;
                    for level in &view.levels {
                        json.element(|json| {
                            json.field("from", utc(started(level.start)).as_str());
                            json.field("to", utc(started(level.end - 1)).as_str());
                            json.field("runs", level.end - level.start);
                            json.field("median", level.median);
                        });
                    }
                });
            });
        }
    });
    json.array("tools", |json| {
        for tool in &analysis.tools {
            json.element(|json| {
                json.field("name", history.tool_name(tool.tool));
                json.field("attempts", tool.attempts);
                json.field("succeeded", tool.succeeded);
                json.field("build_p50", tool.build.map(|s| s.p50));
                json.field("activation_p50", tool.activation.map(|s| s.p50));
                json.field("activation_share", tool.activation_share);
            });
        }
    });
    let view = analysis.view(history, Metric::Build);
    json.array("rebuilds", |json| {
        for (position, &index) in analysis.rows.iter().enumerate() {
            let rebuild = &history.rebuilds[index as usize];
            let facts = scope.facts.get(rebuild.started);
            json.element(|json| {
                json.field("started", utc(rebuild.started).as_str());
                json.field("tool", history.tool_name(rebuild.tool));
                json.field("kind", rebuild.kind.label());
                json.field("outcome", rebuild.outcome().label());
                json.field("exit", i64::from(rebuild.exit));
                for metric in Metric::ALL {
                    json.field(metric.label(), metric.value(rebuild));
                }
                json.field(
                    "activation_kind",
                    rebuild.activation.map(|a| a.kind.label()),
                );
                json.field(
                    "outlier",
                    view.outliers[position].map(|o| match o.direction {
                        Direction::Slow => "slow",
                        Direction::Fast => "fast",
                    }),
                );
                json.field("revision", facts.and_then(|f| f.revision.as_deref()));
                json.field(
                    "derivations",
                    facts.and_then(|f| f.derivations).map(|n| n as usize),
                );
                json.field("lock_changed", scope.facts.lock_changed(rebuild.started));
            });
        }
    });
    json.end('}');
    json.out.push('\n');
    json.out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        analysis::Query,
        fixtures::{SAMPLE, at},
    };

    fn report(text: &str, filter: &Filter, color: bool, last: Option<usize>) -> String {
        let history = History::parse(text);
        let scope = Scope {
            history: &history,
            filter,
            facts: &Facts::default(),
            metric: Metric::Build,
            last,
            now: at("2026-11-05T00:00:00Z"),
        };
        render(&scope, &Style { color, width: 100 })
    }

    #[test]
    fn lists_successful_builds_with_activation_and_summary() {
        let text = "2026-11-02T16:29:46Z,build,622,0\n\
                    2026-11-02T16:40:21Z,activate,122,0\n\
                    2026-11-02T17:00:00Z,build,5,1\n\
                    2026-11-03T22:45:34Z,build,45,0\n";
        let out = report(text, &Filter::default(), false, None);
        assert!(out.contains("2 successful builds"), "{out}");
        assert!(out.contains("10m 22s"));
        assert!(out.contains("2m 02s"));
        assert!(out.contains("median 5m 33s"));
        assert!(out.contains("failed: 1 of 3 rebuilds, 5s spent"));
        assert!(!out.contains('\x1b'));
        assert!(report(text, &Filter::default(), true, None).contains('\x1b'));
    }

    #[test]
    fn describes_tools_filters_failures_and_malformed_lines() {
        let out = report(SAMPLE, &Filter::default(), false, None);
        assert!(
            out.contains("by tool: pinned 2 builds, median 5m 33s · nh 1 build, median 1m 30s"),
            "{out}"
        );
        assert!(out.contains("skipped 1 malformed line(s): 7"));
        let history = History::parse(SAMPLE);
        let filter = Filter {
            tool: history.tool_named("nh"),
            ..Filter::default()
        };
        let out = report(SAMPLE, &filter, false, None);
        assert!(out.contains("1 successful build (nh)"), "{out}");
        let filter = Filter {
            include_failed: true,
            query: Query::parse("pinned"),
            ..Filter::default()
        };
        let out = report(SAMPLE, &filter, false, None);
        assert!(out.contains("matching \"pinned\""), "{out}");
        assert!(out.contains("failed (exit 1)"), "{out}");
    }

    #[test]
    fn rows_align_and_can_be_limited() {
        let out = report(SAMPLE, &Filter::default(), false, None);
        let rows: Vec<&str> = out
            .lines()
            .filter(|l| l.ends_with("pinned") || l.ends_with("nh"))
            .collect();
        assert_eq!(rows.len(), 3);
        let tool_column = |row: &str| row[..row.rfind("  ").unwrap()].chars().count();
        assert!(
            rows.iter().all(|r| tool_column(r) == tool_column(rows[0])),
            "{out}"
        );
        let out = report(SAMPLE, &Filter::default(), false, Some(1));
        assert!(out.contains("… 2 earlier rebuilds"), "{out}");
        let listed = out
            .lines()
            .filter(|l| l.ends_with("pinned") || l.ends_with("nh"))
            .count();
        assert_eq!(listed, 1, "{out}");
    }

    #[test]
    fn reports_levels_and_recent_comparisons() {
        let mut text = String::new();
        for day in 0..40i64 {
            let started = at("2026-10-01T10:00:00Z") + day * 86_400;
            let time = chrono::DateTime::from_timestamp(started, 0).unwrap();
            let seconds = if day >= 20 { 600 } else { 90 } + day * 37 % 23;
            text += &format!("{},build,{seconds},0\n", time.format("%Y-%m-%dT%H:%M:%SZ"));
        }
        let history = History::parse(&text);
        let scope = Scope {
            history: &history,
            filter: &Filter::default(),
            facts: &Facts::default(),
            metric: Metric::Build,
            last: None,
            now: at("2026-11-10T00:00:00Z"),
        };
        let out = render(
            &scope,
            &Style {
                color: false,
                width: 100,
            },
        );
        assert!(out.contains("level shift on 21 Oct"), "{out}");
        assert!(out.contains("95% CI"), "{out}");
        assert!(out.contains("typically"), "{out}");
    }

    #[test]
    fn summaries_follow_the_metric() {
        let history = History::parse(SAMPLE);
        let scope = Scope {
            history: &history,
            filter: &Filter::default(),
            facts: &Facts::default(),
            metric: Metric::Activation,
            last: None,
            now: at("2026-11-05T00:00:00Z"),
        };
        let out = render(
            &scope,
            &Style {
                color: false,
                width: 100,
            },
        );
        assert!(out.contains("activation median 1m 11s"), "{out}");
        assert!(!out.contains("of build and activation time"), "{out}");
    }

    #[test]
    fn json_is_well_formed() {
        let history = History::parse(SAMPLE);
        let filter = Filter {
            include_failed: true,
            ..Filter::default()
        };
        let scope = Scope {
            history: &history,
            filter: &filter,
            facts: &Facts::default(),
            metric: Metric::Build,
            last: None,
            now: at("2026-11-05T00:00:00Z"),
        };
        let out = render_json(&scope, "/tmp/\"times\".csv");
        assert!(out.starts_with('{') && out.ends_with("}\n"), "{out}");
        assert!(out.contains(r#""file":"/tmp/\"times\".csv""#), "{out}");
        assert!(out.contains(r#""tools":[{"name":"pinned""#), "{out}");
        assert!(out.contains(r#""outcome":"failed","exit":1"#), "{out}");
        assert!(out.contains(r#""median_ci95":[]"#), "{out}");
        assert!(
            !out.contains(",,")
                && !out.contains("{,")
                && !out.contains("[,")
                && !out.contains(",}"),
            "{out}"
        );
        // Brackets balance outside strings.
        let mut depth = 0i32;
        let mut in_string = false;
        let mut escaped = false;
        for c in out.chars() {
            match (in_string, escaped, c) {
                (true, true, _) => escaped = false,
                (true, false, '\\') => escaped = true,
                (_, false, '"') => in_string = !in_string,
                (false, _, '{' | '[') => depth += 1,
                (false, _, '}' | ']') => depth -= 1,
                _ => {}
            }
            assert!(depth >= 0);
        }
        assert_eq!(depth, 0);
    }
}

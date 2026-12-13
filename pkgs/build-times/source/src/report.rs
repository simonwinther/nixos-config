//! Plain-text report for pipes, logs and terminals without interaction.

use crate::{
    analysis::{Analysis, Filter, Metric, Period},
    format,
    history::{History, Kind, Timestamp},
    stats::Direction,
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

const DATE_WIDTH: usize = 18;
const DURATION_WIDTH: usize = 9;
const TOOL_WIDTH: usize = 8;
/// Outliers listed by name before the rest are only counted.
const LISTED_OUTLIERS: usize = 5;

pub fn render(history: &History, filter: &Filter, style: &Style, now: Timestamp) -> String {
    let analysis = Analysis::new(history, filter, Metric::Build, 5, now);
    let mut out = String::new();
    let builds = analysis
        .rows
        .iter()
        .map(|&i| &history.rebuilds[i as usize])
        .filter(|r| r.succeeded() && r.kind == Kind::Build)
        .count();
    let mut scope = Vec::new();
    if let Some(tool) = filter.tool {
        scope.push(history.tool_name(tool).to_owned());
    }
    if filter.period != Period::All {
        scope.push(filter.period.label());
    }
    let scope = if scope.is_empty() {
        String::new()
    } else {
        format!(" ({})", scope.join(", "))
    };
    let _ = writeln!(
        out,
        "{}{}",
        style.paint("1", "NixOS build times"),
        style.dim(&format!(
            "  ·  {builds} successful build{}{scope}, oldest first",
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
    for (position, &index) in analysis.rows.iter().enumerate() {
        let rebuild = &history.rebuilds[index as usize];
        let seconds = f64::from(rebuild.seconds);
        let bar = format::bar(seconds, longest, bar_width);
        let padded = format!("{bar:bar_width$}");
        let bar = match analysis.outliers[position].map(|o| o.direction) {
            Some(Direction::Slow) => style.paint("31", &padded),
            _ => style.paint("32", &padded),
        };
        let build = format::duration(seconds);
        let tool = match rebuild.kind {
            Kind::Build => history.tool_name(rebuild.tool).to_owned(),
            Kind::Update => format!("{} update", history.tool_name(rebuild.tool)),
        };
        let activation = match rebuild.activation {
            Some(a) => format::duration(f64::from(a.seconds)),
            None => style.dim("—"),
        };
        // Width padding must not count escape codes.
        let activation = format!(
            "{}{activation}",
            " ".repeat(
                DURATION_WIDTH.saturating_sub(if rebuild.activation.is_some() {
                    activation.chars().count()
                } else {
                    1
                })
            )
        );
        let _ = writeln!(
            out,
            "{} {bar}  {build:>DURATION_WIDTH$} {activation}  {}",
            style.dim(&format!(
                "{:DATE_WIDTH$}",
                format::time(rebuild.started, "%a %d %b  %H:%M")
            )),
            style.dim(&tool),
        );
    }
    out.push('\n');

    let item = |label: &str, value: String| format!("{}{value}", style.dim(&format!("{label} ")));
    let separator = style.dim(" · ");
    if let Some(build) = analysis.summary(Metric::Build) {
        let last = analysis.values.iter().rev().flatten().next().copied();
        let mut parts = vec![
            item("median", format::duration(build.p50)),
            item("p90", format::duration(build.p90)),
            item("fastest", format::duration(build.min)),
            item("slowest", format::duration(build.max)),
        ];
        if let Some(last) = last {
            parts.push(item("last", format::duration(last)));
        }
        let _ = writeln!(out, "{}", parts.join(&separator));
    }
    if let Some(activation) = analysis.summary(Metric::Activation) {
        let mut parts = vec![item("activation median", format::duration(activation.p50))];
        let (paired_build, paired_activation) = analysis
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
        let total_paired = paired_build + paired_activation;
        if total_paired > 0.0 {
            parts.push(style.dim(&format!(
                "{:.0}% of build and activation time",
                paired_activation / total_paired * 100.0
            )));
        }
        let _ = writeln!(out, "{}", parts.join(&separator));
    }
    let mut trend_parts = Vec::new();
    if let Some(trend) = analysis.trend {
        let direction = format::trend(trend.per_30_days);
        trend_parts.push(item("trend", direction));
    }
    if let Some((change, window)) = analysis.recent {
        trend_parts.push(item(
            &format!("last {window} vs previous {window}"),
            format::change(change),
        ));
    }
    if !trend_parts.is_empty() {
        let _ = writeln!(out, "{}", trend_parts.join(&separator));
    }
    if analysis.tools.len() > 1 {
        let tools: Vec<String> = analysis
            .tools
            .iter()
            .filter_map(|tool| {
                let build = tool.build.as_ref()?;
                Some(format!(
                    "{} {} build{}, median {}",
                    history.tool_name(tool.tool),
                    build.count,
                    if build.count == 1 { "" } else { "s" },
                    format::duration(build.p50)
                ))
            })
            .collect();
        let _ = writeln!(out, "{}{}", style.dim("by tool: "), tools.join(&separator));
    }
    if analysis.failures > 0 {
        let _ = writeln!(
            out,
            "{}",
            style.paint(
                "31",
                &format!(
                    "failed: {} of {} rebuilds, {} spent",
                    analysis.failures,
                    analysis.attempts,
                    format::duration(analysis.failed_seconds)
                )
            )
        );
    }
    let outliers: Vec<String> = analysis
        .outliers
        .iter()
        .enumerate()
        .filter_map(|(position, outlier)| {
            let outlier = outlier.as_ref()?;
            let rebuild = &history.rebuilds[analysis.rows[position] as usize];
            Some(format!(
                "{} {} ({})",
                format::time(rebuild.started, "%a %d %b %H:%M"),
                format::duration(f64::from(rebuild.seconds)),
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
        let _ = writeln!(out, "{}{listed}", style.dim("outliers: "));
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::{SAMPLE, at};

    fn report(text: &str, filter: &Filter, color: bool) -> String {
        let history = History::parse(text);
        render(
            &history,
            filter,
            &Style { color, width: 100 },
            at("2026-11-05T00:00:00Z"),
        )
    }

    #[test]
    fn lists_successful_builds_with_activation_and_summary() {
        let text = "2026-11-02T16:29:46Z,build,622,0\n\
                    2026-11-02T16:40:21Z,activate,122,0\n\
                    2026-11-02T17:00:00Z,build,5,1\n\
                    2026-11-03T22:45:34Z,build,45,0\n";
        let out = report(text, &Filter::default(), false);
        assert!(out.contains("2 successful builds"), "{out}");
        assert!(out.contains("10m 22s"));
        assert!(out.contains("2m 02s"));
        assert!(out.contains("median 5m 33s"));
        assert!(out.contains("failed: 1 of 3 rebuilds, 5s spent"));
        assert!(!out.contains('\x1b'));
        assert!(report(text, &Filter::default(), true).contains('\x1b'));
    }

    #[test]
    fn describes_tools_filters_and_malformed_lines() {
        let out = report(SAMPLE, &Filter::default(), false);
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
        let out = report(SAMPLE, &filter, false);
        assert!(out.contains("1 successful build (nh)"), "{out}");
    }

    #[test]
    fn rows_align_regardless_of_activation() {
        let out = report(SAMPLE, &Filter::default(), false);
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
    }
}

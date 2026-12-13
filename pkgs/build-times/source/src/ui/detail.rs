//! One rebuild in detail, compared with its context: the side panel on wide
//! terminals and the `i` overlay everywhere.

use super::{theme, widgets::title};
use crate::{
    analysis::Metric,
    app::App,
    format,
    history::{Kind, Outcome},
    stats::{self, Direction},
};
use ratatui::{
    Frame,
    layout::Rect,
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{Block, BorderType, Padding, Paragraph, Wrap},
};

const LABEL: usize = 12;

fn row<'a>(label: &str, value: impl Into<Span<'a>>) -> Line<'a> {
    Line::from(vec![
        Span::styled(format!("{label:<LABEL$}"), theme::muted()),
        value.into(),
    ])
}

fn section(name: &str) -> Line<'static> {
    Line::styled(format!("── {name} "), theme::muted())
}

/// Difference from a reference value, absolute and relative.
fn compared<'a>(label: &str, value: f64, reference: f64) -> Line<'a> {
    let ratio = if reference > 0.0 {
        value / reference - 1.0
    } else {
        f64::NAN
    };
    row(
        label,
        Span::styled(
            format!(
                "{} ({})",
                format::signed_duration(value - reference),
                format::change(ratio)
            ),
            theme::change(ratio),
        ),
    )
}

/// The detail lines for the rebuild at `position`, `width` columns wide.
pub fn lines(app: &App, position: usize, width: usize) -> Vec<Line<'static>> {
    let rebuild = app.rebuild_at(position).clone();
    let analysis = &app.analysis;
    let view = app.view();
    let metric = app.metric;
    let facts = app.logs.facts.get(rebuild.started);
    let mut lines = vec![
        Line::styled(
            format::time(rebuild.started, "%A %d %B %Y"),
            theme::strong(),
        ),
        Line::from(vec![
            Span::raw(format::time(rebuild.started, "%H:%M:%S")),
            Span::styled(
                format!(
                    "  {} · {} · line {}",
                    format::ago(rebuild.started, app.now),
                    app.tool_name(rebuild.tool),
                    rebuild.line
                ),
                theme::muted(),
            ),
        ]),
        Line::from(""),
    ];
    let status = match (rebuild.outcome(), rebuild.kind) {
        (Outcome::Succeeded, Kind::Build) => {
            Span::styled("✓ built", Style::new().fg(theme::FASTER))
        }
        (Outcome::Succeeded, Kind::Update) => Span::styled(
            "✓ update: fetch, build, switch",
            Style::new().fg(theme::FASTER),
        ),
        (Outcome::Interrupted, _) => Span::styled(
            format!("⊘ interrupted (exit {})", rebuild.exit),
            Style::new().fg(theme::ACCENT).add_modifier(Modifier::BOLD),
        ),
        (Outcome::Killed, _) => Span::styled(
            format!("☠ killed (exit {}), likely out of memory", rebuild.exit),
            Style::new().fg(theme::FAILED).add_modifier(Modifier::BOLD),
        ),
        (Outcome::Failed, _) => Span::styled(
            format!("✗ failed with exit {}", rebuild.exit),
            Style::new().fg(theme::FAILED).add_modifier(Modifier::BOLD),
        ),
    };
    lines.push(row("status", status));
    if let (false, Some(error)) = (rebuild.succeeded(), facts.and_then(|f| f.error.as_deref())) {
        lines.push(Line::styled(
            error.to_owned(),
            Style::new().fg(theme::FAILED),
        ));
    }
    for m in Metric::ALL {
        let value = if rebuild.succeeded() {
            format::optional_duration(m.value(&rebuild))
        } else if m == Metric::Build {
            format::duration(f64::from(rebuild.seconds))
        } else {
            "—".into()
        };
        let mut style = Style::new().fg(theme::metric(m));
        if m == metric {
            style = style.add_modifier(Modifier::BOLD);
        }
        let mut spans = vec![
            Span::styled(format!("{:<LABEL$}", m.label()), theme::muted()),
            Span::styled(value, style),
        ];
        if m == Metric::Activation
            && let Some(activation) = rebuild.activation
        {
            spans.push(Span::styled(
                format!("  {}", activation.kind.label()),
                theme::muted(),
            ));
        }
        lines.push(Line::from(spans));
    }
    if rebuild.failed_activations > 0 {
        lines.push(row(
            "",
            Span::styled(
                format!(
                    "{} before success",
                    format::count(usize::from(rebuild.failed_activations), "failed activation")
                ),
                Style::new().fg(theme::FAILED),
            ),
        ));
    }
    if let (Some(build), Some(activation)) = (rebuild.build_seconds(), rebuild.activation) {
        lines.push(split_bar(
            f64::from(build),
            f64::from(activation.seconds),
            width,
        ));
    }

    if let Some(value) = view.values[position] {
        lines.push(Line::from(""));
        lines.push(section(&format!("{} compared", metric.label())));
        if let Some(summary) = analysis.summary(metric) {
            lines.push(compared("vs p50", value, summary.p50));
        }
        let previous = view.values[..position].iter().rev().flatten().next();
        if let Some(previous) = previous {
            lines.push(compared("vs previous", value, *previous));
        }
        if let Some(baseline) = app
            .pinned_position()
            .filter(|p| *p != position)
            .and_then(|p| view.values[p])
        {
            lines.push(compared("vs baseline", value, baseline));
        }
        if let Some(level) = view
            .levels
            .iter()
            .find(|l| (l.start..l.end).contains(&position))
            .filter(|_| view.levels.len() > 1)
        {
            lines.push(compared("vs level", value, level.median));
        }
        let sorted = &analysis.sorted[metric.index()];
        let rank = stats::percentile_rank(sorted, value);
        lines.push(row(
            "percentile",
            Span::raw(format!(
                "{} of {}",
                format::ordinal((rank * 100.0).round() as u32),
                sorted.len()
            )),
        ));
        if let Some(Some(smoothed)) = app.smoothed().get(position) {
            lines.push(row(
                &app.smoother().label(),
                Span::styled(format::duration(*smoothed), Style::new().fg(theme::TREND)),
            ));
        }
        if let Some(spread) = view.spread {
            let score = spread.score(value);
            let shown = format!("{score:+.1}").replace('-', "−");
            let verdict = match view.outliers[position].map(|o| o.direction) {
                Some(Direction::Slow) => Span::styled(
                    format!("{shown}  ▲ unusually slow"),
                    Style::new().fg(theme::SLOWER),
                ),
                Some(Direction::Fast) => Span::styled(
                    format!("{shown}  ▼ unusually fast"),
                    Style::new().fg(theme::ACTIVATION),
                ),
                None => Span::styled(format!("{shown}  typical"), theme::muted()),
            };
            lines.push(row("robust z", verdict));
        }
    }

    if let Some(facts) = facts {
        lines.push(Line::from(""));
        lines.push(section("source"));
        if let Some(revision) = facts.revision.as_deref() {
            lines.push(row(
                "revision",
                Span::raw(format::short_hash(revision).to_owned()),
            ));
        }
        if let Some(lock) = facts.lock.as_deref() {
            let mut spans = vec![
                Span::styled(format!("{:<LABEL$}", "flake.lock"), theme::muted()),
                Span::raw(format::short_hash(lock).to_owned()),
            ];
            if app.logs.facts.lock_changed(rebuild.started) {
                spans.push(Span::styled("  ▿ updated", Style::new().fg(theme::LOCK)));
            }
            lines.push(Line::from(spans));
        }
        if let Some(version) = facts.version() {
            lines.push(row("NixOS", Span::raw(version.to_owned())));
        }
        if let Some(derivations) = facts.derivations {
            lines.push(row(
                "built",
                Span::raw(format::count(derivations as usize, "derivation")),
            ));
        }
        if let Some(fetched) = facts.fetched {
            let size = facts
                .download
                .map_or_else(String::new, |b| format!(", {}", format::bytes(b)));
            lines.push(row(
                "fetched",
                Span::raw(format!("{}{size}", format::count(fetched as usize, "path"))),
            ));
        }
    }

    lines.push(Line::from(""));
    let log = app.logs.get(rebuild.started).map(|log| log.bytes);
    let mut keys = vec![
        Span::styled("b", theme::key()),
        Span::styled(" baseline", theme::muted()),
    ];
    match log {
        Some(bytes) => {
            lines.push(row("log", Span::raw(format::bytes(bytes))));
            keys.splice(
                0..0,
                [
                    Span::styled("⏎", theme::key()),
                    Span::styled(" log   ", theme::muted()),
                ],
            );
        }
        None if app.logs.index.is_none() => {
            lines.push(row("log", Span::styled("indexing…", theme::muted())));
        }
        None => lines.push(row("log", Span::styled("none recorded", theme::muted()))),
    }
    lines.push(Line::from(keys));
    lines
}

pub fn heading(app: &App, position: usize) -> Line<'static> {
    title([
        Span::styled("Rebuild ", theme::title()),
        Span::styled(
            format!("{} of {}", position + 1, app.analysis.rows.len()),
            Style::new().fg(theme::ACCENT),
        ),
    ])
}

pub fn draw(frame: &mut Frame, area: Rect, app: &App) {
    let Some(position) = app.selected_position() else {
        return;
    };
    let width = usize::from(area.width.saturating_sub(4));
    let block = Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(theme::border())
        .title(heading(app, position))
        .padding(Padding::horizontal(1));
    frame.render_widget(
        Paragraph::new(lines(app, position, width))
            .wrap(Wrap { trim: false })
            .block(block),
        area,
    );
}

/// Build and activation as shares of one bar.
fn split_bar(build: f64, activation: f64, width: usize) -> Line<'static> {
    let total = build + activation;
    if total <= 0.0 || width < 4 {
        return Line::from("");
    }
    let build_cells = ((build / total) * width as f64).round() as usize;
    let build_cells = build_cells.clamp(usize::from(build > 0.0), width);
    Line::from(vec![
        Span::styled("▆".repeat(build_cells), Style::new().fg(theme::BUILD)),
        Span::styled(
            "▆".repeat(width - build_cells),
            Style::new().fg(theme::ACTIVATION),
        ),
    ])
}

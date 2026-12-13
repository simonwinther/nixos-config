//! The selected rebuild in detail, compared with its context.

use super::{theme, title};
use crate::{
    analysis::Metric,
    app::App,
    format,
    history::Kind,
    stats::{self, Direction},
};
use ratatui::{
    Frame,
    layout::Rect,
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{Block, BorderType, Padding, Paragraph},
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

pub fn draw(frame: &mut Frame, area: Rect, app: &mut App) {
    let Some(position) = app.selected_position() else {
        return;
    };
    let rebuild = app.rebuild_at(position).clone();
    let analysis = &app.analysis;
    let metric = app.metric;
    let width = usize::from(area.width.saturating_sub(4));
    let mut lines = vec![
        Line::styled(
            format::time(rebuild.started, "%A %d %B %Y"),
            theme::strong(),
        ),
        Line::from(vec![
            Span::raw(format::time(rebuild.started, "%H:%M:%S")),
            Span::styled(
                format!("  {} · line {}", app.tool_name(rebuild.tool), rebuild.line),
                theme::muted(),
            ),
        ]),
        Line::from(""),
    ];
    if rebuild.succeeded() {
        let status = match rebuild.kind {
            Kind::Build => "✓ built",
            Kind::Update => "✓ update: fetch, build, switch",
        };
        lines.push(row(
            "status",
            Span::styled(status, Style::new().fg(theme::FASTER)),
        ));
    } else {
        lines.push(row(
            "status",
            Span::styled(
                format!("✗ failed with exit {}", rebuild.exit),
                Style::new().fg(theme::FAILED).add_modifier(Modifier::BOLD),
            ),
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
                    "{} failed activation attempt(s)",
                    rebuild.failed_activations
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

    if let Some(value) = analysis.values[position] {
        lines.push(Line::from(""));
        lines.push(section(&format!("{} compared", metric.label())));
        if let Some(summary) = analysis.summary(metric) {
            lines.push(compared("vs p50", value, summary.p50));
            lines.push(compared("vs mean", value, summary.mean));
        }
        let previous = analysis.values[..position].iter().rev().flatten().next();
        if let Some(previous) = previous {
            lines.push(compared("vs previous", value, *previous));
        }
        if let Some(baseline) = app
            .pinned
            .filter(|i| Some(*i) != app.selected_index())
            .and_then(|i| analysis.position(i))
            .and_then(|p| analysis.values[p])
        {
            lines.push(compared("vs baseline", value, baseline));
        }
        let rank = stats::percentile_rank(&analysis.sorted, value);
        lines.push(row(
            "percentile",
            Span::raw(format!(
                "{} of {}",
                format::ordinal((rank * 100.0).round() as u32),
                analysis.sorted.len()
            )),
        ));
        if let Some(rolling) = analysis.rolling[position] {
            lines.push(row(
                &format!("mean({})", app.rolling_window),
                Span::styled(format::duration(rolling), Style::new().fg(theme::ROLLING)),
            ));
        }
        if let Some(spread) = analysis.spread {
            let score = spread.score(value);
            let verdict = match analysis.outliers[position].map(|o| o.direction) {
                Some(Direction::Slow) => Span::styled(
                    format!("{score:+.1}  ▲ unusually slow"),
                    Style::new().fg(theme::SLOWER),
                ),
                Some(Direction::Fast) => Span::styled(
                    format!("{score:+.1}  ▼ unusually fast"),
                    Style::new().fg(theme::ACTIVATION),
                ),
                None => Span::styled(format!("{score:+.1}  typical"), theme::muted()),
            };
            lines.push(row("robust z", verdict));
        }
    }

    lines.push(Line::from(""));
    let log = app.log_for(rebuild.started).map(|log| log.bytes);
    let mut keys = vec![
        Span::styled("b", Style::new().fg(theme::ACCENT)),
        Span::styled(" set baseline", theme::muted()),
    ];
    match log {
        Some(bytes) => {
            lines.push(row("log", Span::raw(format::bytes(bytes))));
            keys.splice(
                0..0,
                [
                    Span::styled("⏎", Style::new().fg(theme::ACCENT)),
                    Span::styled(" view log   ", theme::muted()),
                ],
            );
        }
        None => lines.push(row("log", Span::styled("none recorded", theme::muted()))),
    }
    lines.push(Line::from(keys));

    let heading = title([
        Span::styled("Rebuild ", theme::title()),
        Span::styled(
            format!("{} of {}", position + 1, app.analysis.rows.len()),
            Style::new().fg(theme::ACCENT),
        ),
    ]);
    let block = Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(theme::border())
        .title(heading)
        .padding(Padding::horizontal(1));
    frame.render_widget(Paragraph::new(lines).block(block), area);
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

//! The duration chart: a braille canvas with hand-placed axes so mouse input
//! maps exactly to data coordinates.

use super::{theme, title};
use crate::{
    analysis::Metric,
    app::{App, Plot, XAxis},
    format,
    stats::{self, Direction},
};
use ratatui::{
    Frame,
    buffer::Buffer,
    layout::{Alignment, Position, Rect},
    style::{Color, Modifier, Style},
    symbols::Marker,
    text::{Line, Span},
    widgets::{
        Block, BorderType, Borders, Clear, Paragraph,
        canvas::{Canvas, Line as Segment, Points},
    },
};
use std::ops::Range;

/// Log-scale ticks: 1s, 10s, 1m, 10m, 1h, 10h.
const LOG_TICKS: [f64; 6] = [1.0, 10.0, 60.0, 600.0, 3600.0, 36_000.0];
const TIME_STEPS: [i64; 14] = [
    3600,
    3 * 3600,
    6 * 3600,
    12 * 3600,
    86_400,
    2 * 86_400,
    7 * 86_400,
    14 * 86_400,
    30 * 86_400,
    61 * 86_400,
    91 * 86_400,
    182 * 86_400,
    365 * 86_400,
    730 * 86_400,
];

struct YScale {
    log: bool,
    high: f64,
    ticks: Vec<f64>,
}

impl YScale {
    fn new(peak: f64, rows: u16, log: bool) -> Self {
        let parts = usize::from((rows / 2).clamp(2, 6));
        if log {
            let top = LOG_TICKS
                .iter()
                .copied()
                .find(|t| *t >= peak * 1.05)
                .unwrap_or(peak.max(1.0) * 1.05);
            let ticks: Vec<f64> = LOG_TICKS.iter().copied().filter(|t| *t <= top).collect();
            return Self {
                log,
                high: top,
                ticks,
            };
        }
        let step = stats::duration_step(peak.max(1.0) * 1.05, parts);
        let high = ((peak.max(1.0) * 1.05) / step).ceil() * step;
        let ticks = (0..=(high / step).round() as usize)
            .map(|i| i as f64 * step)
            .collect();
        Self { log, high, ticks }
    }

    /// Plot coordinate of a duration.
    fn y(&self, seconds: f64) -> f64 {
        if self.log {
            seconds.max(1.0).log10()
        } else {
            seconds
        }
    }

    fn bounds(&self) -> [f64; 2] {
        [self.y(if self.log { 1.0 } else { 0.0 }), self.y(self.high)]
    }
}

pub fn draw(frame: &mut Frame, area: Rect, app: &mut App, show_selection_title: bool) {
    let metric = app.metric;
    let color = theme::metric(metric);
    let secondary = metric == Metric::Build && app.show_activation;
    let mut series_names = vec![(metric.label().to_owned(), color)];
    if secondary {
        series_names.push(("activation".to_owned(), theme::ACTIVATION));
    }
    if app.rolling_window > 0 {
        series_names.push((format!("mean({})", app.rolling_window), theme::ROLLING));
    }
    let legend = |compact: bool| -> Vec<Span<'static>> {
        let mut spans = Vec::new();
        for (name, color) in &series_names {
            let name = if compact {
                name.chars().take(4).collect()
            } else {
                name.clone()
            };
            spans.push(Span::styled(
                if spans.is_empty() { "━ " } else { "  ━ " },
                Style::new().fg(*color),
            ));
            spans.push(Span::styled(name, theme::muted()));
        }
        if !compact {
            spans.push(Span::styled("  ┄ p50/p90", theme::muted()));
        }
        spans
    };
    let mut heading = vec![Span::styled(
        if show_selection_title {
            capitalize(metric.label())
        } else {
            format!("{} duration", capitalize(metric.label()))
        },
        theme::title(),
    )];
    if show_selection_title && let Some(position) = app.selected_position() {
        heading.extend(selection_summary(app, position));
    }
    // The selection matters more than the legend when the title row is short.
    let room = usize::from(area.width.saturating_sub(6));
    let heading_width: usize = heading.iter().map(Span::width).sum::<usize>() + 2;
    let legend = [legend(false), legend(true), Vec::new()]
        .into_iter()
        .find(|spans| {
            spans.is_empty()
                || heading_width + spans.iter().map(Span::width).sum::<usize>() + 2 <= room
        })
        .unwrap_or_default();
    let zoomed = app.zoom != (0.0, 1.0);
    let axis = match (app.x_axis, app.log_scale) {
        (XAxis::Sequence, false) => "x: rebuild",
        (XAxis::Sequence, true) => "x: rebuild · y: log",
        (XAxis::Time, false) => "x: time",
        (XAxis::Time, true) => "x: time · y: log",
    };
    let mut bottom = vec![Span::styled(axis, theme::muted())];
    if zoomed {
        bottom.insert(
            0,
            Span::styled("zoomed · 0 reset  ", Style::new().fg(theme::ACCENT)),
        );
    }
    let block = Block::new()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(theme::border())
        .title(title(heading))
        .title(if legend.is_empty() {
            Line::default()
        } else {
            title(legend).alignment(Alignment::Right)
        })
        .title_bottom(title(bottom).alignment(Alignment::Right));
    let inner = block.inner(area);
    frame.render_widget(block, area);
    if inner.width < 12 || inner.height < 4 {
        return;
    }

    let visible = app.visible_positions();
    // Points just outside the window let lines run to its edges.
    let drawn = visible.start.saturating_sub(1)..(visible.end + 1).min(app.analysis.rows.len());
    let peak = peak(app, &visible, secondary);
    let scale = YScale::new(peak, inner.height.saturating_sub(1), app.log_scale);
    let labels: Vec<String> = scale
        .ticks
        .iter()
        .map(|t| format::axis_duration(*t))
        .collect();
    // Room for tick labels and the p50/p90 reference names.
    let label_width = labels
        .iter()
        .map(|l| l.chars().count())
        .max()
        .unwrap_or(1)
        .max(3) as u16
        + 1;
    let plot_area = Rect::new(
        inner.x + label_width,
        inner.y,
        inner.width - label_width,
        inner.height - 1,
    );
    let (x0, x1) = app.x_window();
    let plot = Plot {
        area: plot_area,
        x: [x0, x1],
        y: scale.bounds(),
    };
    app.hits.plot = Some(plot);

    let buffer = frame.buffer_mut();
    for (label, tick) in labels.iter().zip(&scale.ticks) {
        if let Some(row) = plot.row(scale.y(*tick)) {
            let x = plot_area.x - 1 - label.chars().count() as u16;
            buffer.set_string(x, row, label, theme::muted());
            buffer.set_string(plot_area.x - 1, row, "┤", theme::muted());
        }
    }
    for y in plot_area.top()..plot_area.bottom() {
        if buffer[(plot_area.x - 1, y)].symbol() == " " {
            buffer[(plot_area.x - 1, y)]
                .set_symbol("│")
                .set_style(theme::muted());
        }
    }
    let tick_rows: Vec<u16> = scale
        .ticks
        .iter()
        .filter_map(|t| plot.row(scale.y(*t)))
        .collect();
    if let Some(summary) = app.analysis.summary(metric) {
        for (name, value) in [("p90", summary.p90), ("p50", summary.p50)] {
            reference_line(buffer, &plot, scale.y(value), name, &tick_rows);
        }
    }
    draw_x_labels(buffer, app, &plot, inner);

    let columns = usize::from(plot_area.width) * 2;
    let values = &app.analysis.values;
    let primary = series(app, drawn.clone(), &scale, columns, |p| values[p]);
    let rolling = if app.rolling_window > 0 {
        let rolling = &app.analysis.rolling;
        series(app, drawn.clone(), &scale, columns, |p| rolling[p])
    } else {
        Vec::new()
    };
    let activations = if secondary {
        series(app, drawn.clone(), &scale, columns, |p| {
            Metric::Activation.value(app.rebuild_at(p))
        })
    } else {
        Vec::new()
    };
    let cursor = app.selected_position().map(|p| app.x_of(p));
    let [y0, y1] = plot.y;
    let canvas = Canvas::default()
        .marker(Marker::Braille)
        .x_bounds(plot.x)
        .y_bounds(plot.y)
        .paint(|ctx| {
            if let Some(x) = cursor {
                ctx.draw(&Segment::new(x, y0, x, y1, Color::DarkGray));
                ctx.layer();
            }
            for (points, color) in [
                (&rolling, theme::ROLLING),
                (&activations, theme::ACTIVATION),
                (&primary, color),
            ] {
                match points.as_slice() {
                    [] => {}
                    [single] => ctx.draw(&Points {
                        coords: &[*single],
                        color,
                    }),
                    points => {
                        for pair in points.windows(2) {
                            ctx.draw(&Segment::new(
                                pair[0].0, pair[0].1, pair[1].0, pair[1].1, color,
                            ));
                        }
                    }
                }
                ctx.layer();
            }
        });
    frame.render_widget(canvas, plot_area);

    let buffer = frame.buffer_mut();
    draw_markers(buffer, app, &plot, &scale, visible);
    if let Some((start, end)) = app.drag {
        for x in start.min(end)..=start.max(end) {
            for y in plot_area.top()..plot_area.bottom() {
                buffer[(x, y)].set_bg(theme::DRAG);
            }
        }
    }
    if let Some(hover) = app.hover.filter(|h| plot_area.contains(*h))
        && app.drag.is_none()
    {
        draw_tooltip(frame, app, &plot, hover, inner);
    }
}

fn capitalize(text: &str) -> String {
    let mut chars = text.chars();
    chars
        .next()
        .map(|c| c.to_uppercase().chain(chars).collect())
        .unwrap_or_default()
}

/// The largest duration drawn in the window, so zooming rescales the y axis.
fn peak(app: &App, visible: &Range<usize>, secondary: bool) -> f64 {
    let analysis = &app.analysis;
    let mut peak: f64 = 1.0;
    for position in visible.clone() {
        let rebuild = app.rebuild_at(position);
        for value in [analysis.values[position], analysis.rolling[position]]
            .into_iter()
            .flatten()
        {
            peak = peak.max(value);
        }
        if secondary && let Some(activation) = rebuild.activation {
            peak = peak.max(f64::from(activation.seconds));
        }
        if !rebuild.succeeded() && app.metric != Metric::Activation {
            peak = peak.max(f64::from(rebuild.seconds));
        }
    }
    peak
}

/// Points for one series, reduced to the first, lowest, highest and last
/// value per braille column when there are more points than columns.
fn series(
    app: &App,
    positions: Range<usize>,
    scale: &YScale,
    columns: usize,
    value: impl Fn(usize) -> Option<f64>,
) -> Vec<(f64, f64)> {
    let points = positions.filter_map(|p| Some((app.x_of(p), scale.y(value(p)?))));
    let (x0, x1) = app.x_window();
    let count = app.visible_positions().len();
    if count <= columns * 2 || x1 <= x0 {
        return points.collect();
    }
    let mut out = Vec::with_capacity(columns * 4);
    let mut bucket: Option<(i64, [(f64, f64); 4])> = None;
    let flush = |out: &mut Vec<(f64, f64)>, points: [(f64, f64); 4]| {
        let [first, low, high, last] = points;
        let (a, b) = if low.0 <= high.0 {
            (low, high)
        } else {
            (high, low)
        };
        for point in [first, a, b, last] {
            if out.last() != Some(&point) {
                out.push(point);
            }
        }
    };
    for point in points {
        let column = ((point.0 - x0) / (x1 - x0) * columns as f64).floor() as i64;
        match &mut bucket {
            Some((current, [_, low, high, last])) if *current == column => {
                if point.1 < low.1 {
                    *low = point;
                }
                if point.1 > high.1 {
                    *high = point;
                }
                *last = point;
            }
            _ => {
                if let Some((_, points)) = bucket.take() {
                    flush(&mut out, points);
                }
                bucket = Some((column, [point; 4]));
            }
        }
    }
    if let Some((_, points)) = bucket {
        flush(&mut out, points);
    }
    out
}

/// A dotted line across the plot, named in the axis gutter unless a tick
/// label already occupies that row.
fn reference_line(buffer: &mut Buffer, plot: &Plot, y: f64, name: &str, tick_rows: &[u16]) {
    let Some(row) = plot.row(y) else { return };
    let area = plot.area;
    for x in area.left()..area.right() {
        let cell = &mut buffer[(x, row)];
        if cell.symbol() == " " {
            cell.set_symbol("┄").set_style(theme::muted());
        }
    }
    if !tick_rows.contains(&row) {
        let x = area.x - 1 - name.len() as u16;
        buffer.set_string(x, row, name, theme::muted().add_modifier(Modifier::ITALIC));
        buffer.set_string(area.x - 1, row, "┄", theme::muted());
    }
}

fn draw_x_labels(buffer: &mut Buffer, app: &App, plot: &Plot, inner: Rect) {
    let y = inner.bottom() - 1;
    let [x0, x1] = plot.x;
    let width = f64::from(plot.area.width);
    let mut ticks: Vec<(f64, String)> = Vec::new();
    match app.x_axis {
        XAxis::Sequence => {
            let label_width = 8.0;
            let count = (width / (label_width + 4.0)).max(1.0);
            let step = nice_integer((x1 - x0) / count);
            let mut position = (x0 / step).ceil() * step;
            while position <= x1 {
                let index = position as usize;
                if index < app.analysis.rows.len() {
                    let started = app.rebuild_at(index).started;
                    ticks.push((position, format::time(started, "%d %b")));
                }
                position += step;
            }
        }
        XAxis::Time => {
            let span = (x1 - x0).max(1.0);
            let short = span < 3.0 * 86_400.0;
            let label_width = if short { 12.0 } else { 7.0 };
            let count = (width / (label_width + 4.0)).max(1.0);
            let step = TIME_STEPS
                .iter()
                .copied()
                .find(|s| span / *s as f64 <= count)
                .unwrap_or(730 * 86_400);
            let pattern = if step < 86_400 {
                "%d %b %H:%M"
            } else if step < 61 * 86_400 {
                "%d %b"
            } else {
                "%b %Y"
            };
            // Align day-sized steps to local midnight.
            let offset = format::local(x0 as i64).offset().local_minus_utc() as i64;
            let first = ((x0 as i64 + offset) / step + 1) * step - offset;
            let mut at = first;
            while (at as f64) <= x1 {
                ticks.push((at as f64, format::time(at, pattern)));
                at += step;
            }
        }
    }
    let mut free_from = inner.x;
    let mut previous: Option<String> = None;
    for (x, label) in ticks {
        let Some(cell) = plot.cell(x, plot.y[0]) else {
            continue;
        };
        let length = label.chars().count() as u16;
        let start = cell
            .x
            .saturating_sub(length / 2)
            .clamp(inner.x, inner.right().saturating_sub(length));
        if start < free_from || previous.as_deref() == Some(label.as_str()) {
            continue;
        }
        buffer.set_string(start, y, &label, theme::muted());
        free_from = start + length + 2;
        previous = Some(label);
    }
}

fn nice_integer(raw: f64) -> f64 {
    if raw <= 1.0 {
        return 1.0;
    }
    let magnitude = 10f64.powf(raw.log10().floor());
    [1.0, 2.0, 5.0, 10.0]
        .iter()
        .map(|m| m * magnitude)
        .find(|step| *step >= raw)
        .unwrap_or(10.0 * magnitude)
}

fn put(buffer: &mut Buffer, at: Option<Position>, symbol: &str, style: Style) {
    if let Some(at) = at {
        buffer[(at.x, at.y)].set_symbol(symbol).set_style(style);
    }
}

fn draw_markers(
    buffer: &mut Buffer,
    app: &App,
    plot: &Plot,
    scale: &YScale,
    visible: Range<usize>,
) {
    let analysis = &app.analysis;
    // Markers are only legible while they do not crowd each other.
    let sparse = visible.len() <= usize::from(plot.area.width);
    for position in visible {
        let rebuild = app.rebuild_at(position);
        let x = app.x_of(position);
        if !rebuild.succeeded() && app.metric != Metric::Activation {
            let at = plot.cell(x, scale.y(f64::from(rebuild.seconds)));
            put(buffer, at, "✕", Style::new().fg(theme::FAILED));
        } else if let (Some(outlier), Some(value)) =
            (analysis.outliers[position], analysis.values[position])
        {
            let (symbol, color) = match outlier.direction {
                Direction::Slow => ("▲", theme::SLOWER),
                Direction::Fast => ("▼", theme::ACTIVATION),
            };
            put(
                buffer,
                plot.cell(x, scale.y(value)),
                symbol,
                Style::new().fg(color),
            );
        } else if sparse && let Some(value) = analysis.values[position] {
            let at = plot.cell(x, scale.y(value));
            put(buffer, at, "•", Style::new().fg(theme::metric(app.metric)));
        }
    }
    let marker = |position: usize| {
        let value = analysis.values[position]
            .or_else(|| Some(f64::from(app.rebuild_at(position).seconds)))?;
        plot.cell(app.x_of(position), scale.y(value))
    };
    if let Some(position) = app.pinned.and_then(|i| analysis.position(i)) {
        put(buffer, marker(position), "◆", theme::strong());
    }
    if let Some(position) = app.selected_position() {
        put(
            buffer,
            marker(position),
            "●",
            Style::new().fg(theme::ACCENT).add_modifier(Modifier::BOLD),
        );
    }
}

/// Spans describing a rebuild, for the chart title when there is no detail column.
fn selection_summary(app: &App, position: usize) -> Vec<Span<'static>> {
    let rebuild = app.rebuild_at(position);
    let mut spans = vec![
        Span::styled("  ● ", Style::new().fg(theme::ACCENT)),
        Span::raw(format::time(rebuild.started, "%a %d %b %H:%M")),
        Span::styled(format!(" {}", app.tool_name(rebuild.tool)), theme::muted()),
    ];
    if !rebuild.succeeded() {
        spans.push(Span::styled(
            format!("  failed (exit {})", rebuild.exit),
            Style::new().fg(theme::FAILED),
        ));
        return spans;
    }
    spans.push(Span::styled("  build ", theme::muted()));
    spans.push(Span::styled(
        format::optional_duration(Metric::Build.value(rebuild)),
        Style::new().fg(theme::BUILD).add_modifier(Modifier::BOLD),
    ));
    spans.push(Span::styled("  activate ", theme::muted()));
    spans.push(Span::styled(
        format::optional_duration(Metric::Activation.value(rebuild)),
        Style::new().fg(theme::ACTIVATION),
    ));
    spans
}

fn draw_tooltip(frame: &mut Frame, app: &App, plot: &Plot, hover: Position, bounds: Rect) {
    let Some(position) = app.nearest_visible(plot.x_at(hover.x)) else {
        return;
    };
    let rebuild = app.rebuild_at(position);
    let row = |label: &str, value: String, style: Style| {
        Line::from(vec![
            Span::styled(format!("{label:<11}"), theme::muted()),
            Span::styled(value, style),
        ])
    };
    let mut lines = vec![Line::from(vec![
        Span::styled(
            format::time(rebuild.started, "%a %d %b %H:%M"),
            theme::strong(),
        ),
        Span::styled(format!("  {}", app.tool_name(rebuild.tool)), theme::muted()),
    ])];
    if rebuild.succeeded() {
        for metric in Metric::ALL {
            lines.push(row(
                metric.label(),
                format::optional_duration(metric.value(rebuild)),
                Style::new().fg(theme::metric(metric)),
            ));
        }
        if let (Some(value), Some(summary)) = (
            app.analysis.values[position],
            app.analysis.summary(app.metric),
        ) {
            let ratio = value / summary.p50 - 1.0;
            lines.push(row(
                "vs p50",
                format!(
                    "{} ({})",
                    format::signed_duration(value - summary.p50),
                    format::change(ratio)
                ),
                theme::change(ratio),
            ));
        }
    } else {
        lines.push(row(
            "failed",
            format!(
                "exit {} after {}",
                rebuild.exit,
                format::duration(f64::from(rebuild.seconds))
            ),
            Style::new().fg(theme::FAILED),
        ));
    }
    let width = lines.iter().map(Line::width).max().unwrap_or(10) as u16 + 4;
    let height = lines.len() as u16 + 2;
    let x = if hover.x + 2 + width <= bounds.right() {
        hover.x + 2
    } else {
        hover.x.saturating_sub(width + 1).max(bounds.x)
    };
    let y = hover
        .y
        .min(bounds.bottom().saturating_sub(height))
        .max(bounds.y);
    let area = Rect::new(x, y, width, height).intersection(bounds);
    frame.render_widget(Clear, area);
    frame.render_widget(
        Paragraph::new(lines).block(
            Block::bordered()
                .border_type(BorderType::Rounded)
                .border_style(Style::new().fg(theme::ACCENT))
                .padding(ratatui::widgets::Padding::horizontal(1)),
        ),
        area,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn y_scale_uses_readable_ticks() {
        let scale = YScale::new(622.0, 15, false);
        assert_eq!(scale.ticks, [0.0, 120.0, 240.0, 360.0, 480.0, 600.0, 720.0]);
        assert_eq!(scale.high, 720.0);
        // Short plots get fewer, coarser ticks without wasting height.
        let scale = YScale::new(622.0, 7, false);
        assert_eq!(scale.ticks, [0.0, 300.0, 600.0, 900.0]);
        let scale = YScale::new(622.0, 15, true);
        assert_eq!(scale.ticks, [1.0, 10.0, 60.0, 600.0, 3600.0]);
        assert_eq!(scale.bounds(), [0.0, 3600f64.log10()]);
        let scale = YScale::new(0.0, 3, false);
        assert!(scale.high >= 1.0);
    }

    #[test]
    fn integer_steps_are_round() {
        assert_eq!(nice_integer(0.3), 1.0);
        assert_eq!(nice_integer(3.0), 5.0);
        assert_eq!(nice_integer(17.0), 20.0);
        assert_eq!(nice_integer(120.0), 200.0);
    }
}

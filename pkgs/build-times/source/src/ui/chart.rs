//! The duration chart. Bars are drawn cell by cell with eighth-block tops,
//! lines and dots through a braille canvas, and the axes by hand, so mouse
//! input maps exactly to data coordinates.

use super::{
    theme,
    widgets::{self, lower_block, put, title},
};
use crate::{
    analysis::{Metric, Smoother},
    app::{App, ChartStyle, Hits, Plot, XAxis},
    format,
    history::Kind,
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
        Block, BorderType, Borders, Clear, Paragraph, Widget,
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

/// What one rebuild contributes to the chart.
#[derive(Clone, Copy)]
struct Bar {
    /// Lower part (build, or the whole value) and the part stacked on it.
    base: f64,
    stacked: f64,
    color: Color,
}

struct Context<'a> {
    app: &'a App,
    metric: Metric,
    style: ChartStyle,
    /// Activation drawn on top of build bars, or as its own line.
    stack: bool,
    secondary: bool,
    visible: Range<usize>,
}

impl Context<'_> {
    fn bar(&self, position: usize) -> Option<Bar> {
        let app = self.app;
        let rebuild = app.rebuild_at(position);
        if !rebuild.succeeded() {
            return (self.metric != Metric::Activation).then(|| Bar {
                base: f64::from(rebuild.seconds),
                stacked: 0.0,
                color: theme::FAILED,
            });
        }
        let activation = rebuild.activation.map_or(0.0, |a| f64::from(a.seconds));
        match self.metric {
            Metric::Activation => rebuild.activation.map(|a| Bar {
                base: f64::from(a.seconds),
                stacked: 0.0,
                color: theme::ACTIVATION,
            }),
            Metric::Build => rebuild.build_seconds().map(|build| Bar {
                base: f64::from(build),
                stacked: if self.stack { activation } else { 0.0 },
                color: theme::BUILD,
            }),
            Metric::Total if rebuild.kind == Kind::Update => Some(Bar {
                base: f64::from(rebuild.seconds),
                stacked: 0.0,
                color: theme::TOTAL,
            }),
            // Stacked parts of a log-scaled bar would not add up visually.
            Metric::Total if self.app.log_scale => Some(Bar {
                base: f64::from(rebuild.seconds) + activation,
                stacked: 0.0,
                color: theme::TOTAL,
            }),
            Metric::Total => Some(Bar {
                base: f64::from(rebuild.seconds),
                stacked: activation,
                color: theme::BUILD,
            }),
        }
    }

    /// The tallest bar in the window, so zooming rescales.
    fn bar_peak(&self) -> f64 {
        self.visible
            .clone()
            .filter_map(|p| self.bar(p))
            .map(|bar| bar.base + bar.stacked)
            .fold(1.0, f64::max)
    }

    /// Visible failed runs, which line charts mark at their duration.
    fn failures(&self) -> &[usize] {
        within(&self.app.analysis.failure_positions, &self.visible)
    }
}

/// The part of sorted `positions` inside `range`.
fn within<'a>(positions: &'a [usize], range: &Range<usize>) -> &'a [usize] {
    let start = positions.partition_point(|p| *p < range.start);
    let end = positions.partition_point(|p| *p < range.end);
    &positions[start..end]
}

/// A line as runs of (x, seconds) points; time gaps split it into runs.
type Runs = Vec<Vec<(f64, f64)>>;

fn peak_of(series: &[(Runs, Color)]) -> f64 {
    series
        .iter()
        .flat_map(|(runs, _)| runs.iter().flatten())
        .map(|point| point.1)
        .fold(1.0, f64::max)
}

fn resolve_style(app: &App, count: usize, columns: u16) -> ChartStyle {
    match app.style {
        ChartStyle::Auto => {
            let room = match app.x_axis {
                XAxis::Sequence => usize::from(columns),
                XAxis::Time => usize::from(columns) / 2,
            };
            if count <= room {
                ChartStyle::Bars
            } else {
                ChartStyle::Lines
            }
        }
        other => other,
    }
}

pub fn draw(frame: &mut Frame, area: Rect, app: &App, hits: &mut Hits, show_selection_title: bool) {
    let metric = app.metric;
    let visible = app.visible_positions();
    let style = resolve_style(app, visible.len(), area.width.saturating_sub(8));
    let stack = style == ChartStyle::Bars
        && !app.log_scale
        && app.show_activation
        && metric == Metric::Build;
    let secondary = style != ChartStyle::Bars && app.show_activation && metric == Metric::Build;
    let context = Context {
        app,
        metric,
        style,
        stack,
        secondary,
        visible: visible.clone(),
    };
    let lock_in_view = app
        .analysis
        .lock_changes
        .iter()
        .any(|p| visible.contains(p));

    let block = chart_block(app, &context, area, show_selection_title, lock_in_view);
    let inner = block.inner(area);
    frame.render_widget(block, area);
    if inner.width < 14 || inner.height < 5 {
        return;
    }

    let zoomed = app.viewport.is_zoomed();
    let reserved = 1 + u16::from(zoomed);
    let (mut x0, mut x1) = app.x_window();
    if style == ChartStyle::Bars {
        // Half a slot of room so the outer bars are not cut in half.
        let pad = match app.x_axis {
            XAxis::Sequence => 0.5,
            XAxis::Time => (x1 - x0) * 0.01,
        };
        x0 -= pad;
        x1 += pad;
    }
    // Braille columns, near enough before the axis labels are measured.
    let columns = usize::from(inner.width.saturating_sub(6)) * 2;
    let smoothed = smoothed_series(&context, [x0, x1], columns);
    let lines = if style == ChartStyle::Bars {
        Vec::new()
    } else {
        line_series(&context, [x0, x1], columns)
    };
    let mut peak = peak_of(&lines).max(peak_of(&smoothed));
    if style == ChartStyle::Bars {
        peak = peak.max(context.bar_peak());
    } else if context.metric != Metric::Activation {
        for &position in context.failures() {
            peak = peak.max(f64::from(app.rebuild_at(position).seconds));
        }
    }
    let scale = YScale::new(
        peak,
        inner.height.saturating_sub(reserved + 1),
        app.log_scale,
    );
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
        inner.height - reserved,
    );
    let plot = Plot {
        area: plot_area,
        x: [x0, x1],
        y: scale.bounds(),
    };
    hits.plot = Some(plot);

    let buffer = frame.buffer_mut();
    draw_y_axis(buffer, &plot, &scale, &labels);
    match style {
        ChartStyle::Bars => {
            draw_bars(buffer, &context, &plot, &scale);
            if !smoothed.is_empty() {
                let mut layer = Buffer::empty(plot_area);
                canvas(&plot, &scale, smoothed, false).render(plot_area, &mut layer);
                widgets::underlay(buffer, &layer);
            }
        }
        ChartStyle::Lines | ChartStyle::Dots | ChartStyle::Auto => {
            let mut series = smoothed;
            series.extend(lines);
            let dots = style == ChartStyle::Dots;
            canvas(&plot, &scale, series, dots).render(plot_area, buffer);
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
    draw_lock_markers(buffer, &context, &plot);
    if style == ChartStyle::Bars {
        draw_bar_markers(buffer, &context, &plot, &scale);
    } else {
        draw_point_markers(buffer, &context, &plot, &scale);
    }
    if app.smoother() == Smoother::Levels {
        draw_level_labels(buffer, &context, &plot, &scale);
    }
    draw_x_labels(
        buffer,
        app,
        &plot,
        inner.x,
        inner.right(),
        plot_area.bottom(),
    );
    if zoomed {
        let strip = Rect::new(plot_area.x, plot_area.bottom() + 1, plot_area.width, 1);
        draw_overview(buffer, &context, strip);
        hits.overview = Some(strip);
    }
    if let Some((start, end)) = app.drag {
        for x in start.min(end)..=start.max(end) {
            for y in plot_area.top()..plot_area.bottom() {
                if buffer.area.contains((x, y).into()) {
                    buffer[(x, y)].set_bg(theme::DRAG);
                }
            }
        }
    }
    if let Some(hover) = app.hover.filter(|h| plot_area.contains(*h))
        && app.drag.is_none()
    {
        draw_crosshair(buffer, &plot, hover);
        draw_tooltip(frame, &context, &plot, hover, inner);
    }
}

fn chart_block<'a>(
    app: &App,
    context: &Context,
    area: Rect,
    show_selection_title: bool,
    lock_in_view: bool,
) -> Block<'a> {
    let metric = context.metric;
    let bars = context.style == ChartStyle::Bars;
    let swatch = if bars { "█ " } else { "━ " };
    let mut series: Vec<(String, Color, &str)> =
        vec![(metric.label().to_owned(), theme::metric(metric), swatch)];
    if context.stack || context.secondary || (bars && metric == Metric::Total && !app.log_scale) {
        series.push(("activation".to_owned(), theme::ACTIVATION, swatch));
    }
    if !app.smoothed().is_empty() {
        series.push((app.smoother().label(), theme::TREND, "━ "));
    }
    if lock_in_view {
        series.push(("lock update".to_owned(), theme::LOCK, "▿ "));
    }
    let legend = |compact: bool| -> Vec<Span<'static>> {
        let mut spans = Vec::new();
        for (name, color, swatch) in &series {
            let name: String = if compact {
                name.chars().take(5).collect()
            } else {
                name.clone()
            };
            if !spans.is_empty() {
                spans.push(Span::raw("  "));
            }
            spans.push(Span::styled(swatch.to_string(), Style::new().fg(*color)));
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
    let mut bottom = vec![Span::styled(
        format!(
            "{} · {} · {}",
            match app.x_axis {
                XAxis::Sequence => "x: rebuild",
                XAxis::Time => "x: time",
            },
            if app.log_scale { "y: log" } else { "y: linear" },
            context.style.label(),
        ),
        theme::muted(),
    )];
    if app.viewport.is_zoomed() {
        bottom.insert(
            0,
            Span::styled(
                format!("zoom {:.1}× · 0 resets  ", 1.0 / app.viewport.width()),
                Style::new().fg(theme::ACCENT),
            ),
        );
    }
    Block::new()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(theme::border())
        .title(title(heading))
        .title(if legend.is_empty() {
            Line::default()
        } else {
            title(legend).alignment(Alignment::Right)
        })
        .title_bottom(title(bottom).alignment(Alignment::Right))
}

fn capitalize(text: &str) -> String {
    let mut chars = text.chars();
    chars
        .next()
        .map(|c| c.to_uppercase().chain(chars).collect())
        .unwrap_or_default()
}

fn draw_y_axis(buffer: &mut Buffer, plot: &Plot, scale: &YScale, labels: &[String]) {
    let area = plot.area;
    for (label, tick) in labels.iter().zip(&scale.ticks) {
        if let Some(row) = plot.row(scale.y(*tick)) {
            let x = area.x - 1 - label.chars().count() as u16;
            buffer.set_string(x, row, label, theme::muted());
            buffer.set_string(area.x - 1, row, "┤", theme::muted());
        }
    }
    for y in area.top()..area.bottom() {
        if buffer[(area.x - 1, y)].symbol() == " " {
            buffer[(area.x - 1, y)]
                .set_symbol("│")
                .set_style(theme::muted());
        }
    }
}

/// The columns a rebuild's bar covers.
fn bar_columns(context: &Context, plot: &Plot, position: usize) -> Option<Range<u16>> {
    let center = plot.column(context.app.x_of(position))?;
    let count = context.visible.len().max(1) as f64;
    let slot = match context.app.x_axis {
        XAxis::Sequence => f64::from(plot.area.width) / count,
        XAxis::Time => 1.0,
    };
    let width = if slot >= 2.5 {
        ((slot * 0.7).floor() as u16).clamp(1, 7)
    } else {
        1
    };
    let start = center.saturating_sub((width - 1) / 2).max(plot.area.x);
    let end = (start + width).min(plot.area.right());
    Some(start..end)
}

/// Height in eighths of a cell, from the bottom of the plot.
fn eighths(plot: &Plot, scale: &YScale, seconds: f64) -> usize {
    let [y0, y1] = plot.y;
    let fraction = ((scale.y(seconds) - y0) / (y1 - y0)).clamp(0.0, 1.0);
    (fraction * f64::from(plot.area.height) * 8.0).round() as usize
}

fn draw_bars(buffer: &mut Buffer, context: &Context, plot: &Plot, scale: &YScale) {
    let app = context.app;
    let selected = app.selected_position();
    let area = plot.area;
    for position in context.visible.clone() {
        let (Some(bar), Some(columns)) =
            (context.bar(position), bar_columns(context, plot, position))
        else {
            continue;
        };
        let base = eighths(plot, scale, bar.base);
        let top = if bar.stacked > 0.0 {
            eighths(plot, scale, bar.base + bar.stacked)
        } else {
            base
        };
        // A non-zero duration always shows at least a sliver.
        let top = top.max(usize::from(bar.base + bar.stacked > 0.0));
        let (lower, upper) = if selected == Some(position) {
            (theme::ACCENT, theme::ACCENT)
        } else {
            (bar.color, theme::ACTIVATION)
        };
        for row in 0..top.div_ceil(8) {
            let y = area.bottom() - 1 - row as u16;
            let (cell_low, cell_high) = (row * 8, row * 8 + 8);
            let base_part = base.clamp(cell_low, cell_high) - cell_low;
            let top_part = top.clamp(cell_low, cell_high) - cell_low;
            let (symbol, style) = if base_part == 8 {
                ("█", Style::new().fg(lower))
            } else if base_part == 0 {
                (lower_block(top_part), Style::new().fg(upper))
            } else if top_part == 8 && top > base {
                // Build ends mid-cell with activation filling the rest.
                (lower_block(base_part), Style::new().fg(lower).bg(upper))
            } else {
                (lower_block(top_part), Style::new().fg(lower))
            };
            for x in columns.clone() {
                put(buffer, x, y, symbol, style);
            }
        }
    }
}

/// Markers above the bars: outliers, the baseline and the selection.
fn draw_bar_markers(buffer: &mut Buffer, context: &Context, plot: &Plot, scale: &YScale) {
    let app = context.app;
    let view = app.view();
    let pinned = app.pinned_position();
    let area = plot.area;
    for position in context.visible.clone() {
        let (Some(bar), Some(columns)) =
            (context.bar(position), bar_columns(context, plot, position))
        else {
            continue;
        };
        let marker = if pinned == Some(position) {
            Some(("◆", theme::strong()))
        } else {
            match view
                .outliers
                .get(position)
                .copied()
                .flatten()
                .map(|o| o.direction)
            {
                Some(Direction::Slow) => Some(("▲", Style::new().fg(theme::SLOWER))),
                Some(Direction::Fast) => Some(("▼", Style::new().fg(theme::ACTIVATION))),
                None if !app.rebuild_at(position).succeeded() => {
                    Some(("✕", Style::new().fg(theme::FAILED)))
                }
                None => None,
            }
        };
        let Some((symbol, style)) = marker else {
            continue;
        };
        let top_cells = eighths(plot, scale, bar.base + bar.stacked).div_ceil(8) as u16;
        let y = area.bottom().saturating_sub(top_cells + 1).max(area.y);
        let x = columns.start + (columns.end - columns.start - 1) / 2;
        put(buffer, x, y, symbol, style);
    }
}

/// The smoothed line, when one is chosen.
fn smoothed_series(context: &Context, x: [f64; 2], columns: usize) -> Vec<(Runs, Color)> {
    let smoothed = context.app.smoothed();
    if smoothed.is_empty() {
        return Vec::new();
    }
    let drawn = extended(&context.visible, smoothed.len());
    let mut runs = series(context, x, columns, drawn, |p| smoothed[p]);
    if context.app.x_axis == XAxis::Time {
        // What is typical holds until the next rebuild changes it.
        runs = runs.into_iter().map(steps).collect();
    }
    vec![(runs, theme::TREND)]
}

fn steps(run: Vec<(f64, f64)>) -> Vec<(f64, f64)> {
    let mut out = Vec::with_capacity(run.len() * 2);
    for point in run {
        if let Some(&(_, previous)) = out.last() {
            out.push((point.0, previous));
        }
        out.push(point);
    }
    out
}

/// Visible positions plus one on each side, so lines run to the edges.
fn extended(visible: &Range<usize>, len: usize) -> Range<usize> {
    visible.start.saturating_sub(1)..(visible.end + 1).min(len)
}

fn line_series(context: &Context, x: [f64; 2], columns: usize) -> Vec<(Runs, Color)> {
    let app = context.app;
    let view = app.view();
    let drawn = extended(&context.visible, view.values.len());
    let mut out = Vec::new();
    if context.secondary {
        let points = series(context, x, columns, drawn.clone(), |p| {
            Metric::Activation.value(app.rebuild_at(p))
        });
        out.push((points, theme::ACTIVATION));
    }
    let primary = series(context, x, columns, drawn, |p| view.values[p]);
    out.push((primary, theme::metric(context.metric)));
    out
}

/// Points for one series in seconds, reduced to the first, lowest, highest
/// and last value per braille column when there are more points than
/// columns, and split into runs where the time axis has long gaps.
fn series(
    context: &Context,
    [x0, x1]: [f64; 2],
    columns: usize,
    positions: Range<usize>,
    value: impl Fn(usize) -> Option<f64>,
) -> Runs {
    let app = context.app;
    let crowded = positions.len() > columns * 2 && x1 > x0;
    let points = positions.filter_map(|p| Some((app.x_of(p), value(p)?)));
    let reduced: Vec<(f64, f64)> = if crowded {
        reduce(points, x0, x1, columns)
    } else {
        points.collect()
    };
    // On a time axis, a line across a stretch without rebuilds would
    // invent data, so it breaks where one is longer than 8% of the window.
    let gap = match app.x_axis {
        XAxis::Sequence => f64::INFINITY,
        XAxis::Time => (x1 - x0) * 0.08,
    };
    let mut runs: Runs = Vec::new();
    for point in reduced {
        match runs.last_mut() {
            Some(run) if run.last().is_some_and(|last| point.0 - last.0 <= gap) => run.push(point),
            _ => runs.push(vec![point]),
        }
    }
    runs
}

fn reduce(
    points: impl Iterator<Item = (f64, f64)>,
    x0: f64,
    x1: f64,
    columns: usize,
) -> Vec<(f64, f64)> {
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

fn canvas(plot: &Plot, scale: &YScale, series: Vec<(Runs, Color)>, dots: bool) -> impl Widget {
    let (x, y) = (plot.x, plot.y);
    // Seconds become plot coordinates only now that the scale is known.
    let series: Vec<(Runs, Color)> = series
        .into_iter()
        .map(|(runs, color)| {
            let runs = runs
                .into_iter()
                .map(|run| {
                    run.into_iter()
                        .map(|(x, seconds)| (x, scale.y(seconds)))
                        .collect()
                })
                .collect();
            (runs, color)
        })
        .collect();
    Canvas::default()
        .marker(Marker::Braille)
        .x_bounds(x)
        .y_bounds(y)
        .paint(move |ctx| {
            for (runs, color) in &series {
                for run in runs {
                    if dots || run.len() == 1 {
                        ctx.draw(&Points {
                            coords: run,
                            color: *color,
                        });
                    } else {
                        for pair in run.windows(2) {
                            ctx.draw(&Segment::new(
                                pair[0].0, pair[0].1, pair[1].0, pair[1].1, *color,
                            ));
                        }
                    }
                }
                ctx.layer();
            }
        })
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

/// A faint vertical line at each first build after a `flake.lock` update.
fn draw_lock_markers(buffer: &mut Buffer, context: &Context, plot: &Plot) {
    let area = plot.area;
    for &position in &context.app.analysis.lock_changes {
        if !context.visible.contains(&position) {
            continue;
        }
        let Some(x) = plot.column(context.app.x_of(position)) else {
            continue;
        };
        for y in area.top() + 1..area.bottom() {
            if widgets::is_blank(buffer, x, y) {
                put(
                    buffer,
                    x,
                    y,
                    "┊",
                    Style::new().fg(theme::LOCK).add_modifier(Modifier::DIM),
                );
            }
        }
        put(buffer, x, area.top(), "▿", Style::new().fg(theme::LOCK));
    }
}

fn draw_point_markers(buffer: &mut Buffer, context: &Context, plot: &Plot, scale: &YScale) {
    let app = context.app;
    let view = app.view();
    let at = |position: usize, seconds: f64| plot.cell(app.x_of(position), scale.y(seconds));
    if context.metric != Metric::Activation {
        for &position in context.failures() {
            if let Some(cell) = at(position, f64::from(app.rebuild_at(position).seconds)) {
                put(buffer, cell.x, cell.y, "✕", Style::new().fg(theme::FAILED));
            }
        }
    }
    // Points are only legible while they do not crowd each other.
    if context.style == ChartStyle::Lines
        && context.visible.len() <= usize::from(plot.area.width) / 2
    {
        for position in context.visible.clone() {
            if let Some(cell) = view.values[position].and_then(|v| at(position, v)) {
                put(
                    buffer,
                    cell.x,
                    cell.y,
                    "•",
                    Style::new().fg(theme::metric(context.metric)),
                );
            }
        }
    }
    for &position in within(&view.outlier_positions, &context.visible) {
        let (Some(outlier), Some(value)) = (view.outliers[position], view.values[position]) else {
            continue;
        };
        let (symbol, color) = match outlier.direction {
            Direction::Slow => ("▲", theme::SLOWER),
            Direction::Fast => ("▼", theme::ACTIVATION),
        };
        if let Some(cell) = at(position, value) {
            put(buffer, cell.x, cell.y, symbol, Style::new().fg(color));
        }
    }
    let marker = |position: usize| {
        let value =
            view.values[position].unwrap_or_else(|| f64::from(app.rebuild_at(position).seconds));
        at(position, value)
    };
    if let Some(cell) = app.pinned_position().and_then(marker) {
        put(buffer, cell.x, cell.y, "◆", theme::strong());
    }
    if let Some(cell) = app.selected_position().and_then(marker) {
        put(
            buffer,
            cell.x,
            cell.y,
            "●",
            Style::new().fg(theme::ACCENT).add_modifier(Modifier::BOLD),
        );
    }
}

/// Each level's typical duration, written above its line where there is room.
fn draw_level_labels(buffer: &mut Buffer, context: &Context, plot: &Plot, scale: &YScale) {
    let view = context.app.view();
    if view.levels.len() < 2 {
        return;
    }
    for level in &view.levels {
        let start = level.start.max(context.visible.start);
        if start >= level.end.min(context.visible.end) {
            continue;
        }
        let (Some(x), Some(row)) = (
            plot.column(context.app.x_of(start)),
            plot.row(scale.y(level.median)),
        ) else {
            continue;
        };
        let label = format::axis_duration(level.median);
        let y = row.saturating_sub(1).max(plot.area.y);
        let fits = (x..x + label.len() as u16)
            .all(|c| widgets::is_blank(buffer, c, y) && c < plot.area.right());
        if fits {
            buffer.set_string(
                x,
                y,
                &label,
                Style::new().fg(theme::TREND).add_modifier(Modifier::BOLD),
            );
        }
    }
}

fn draw_x_labels(buffer: &mut Buffer, app: &App, plot: &Plot, left: u16, right: u16, y: u16) {
    let [x0, x1] = plot.x;
    let width = f64::from(plot.area.width);
    let mut ticks: Vec<(f64, String)> = Vec::new();
    match app.x_axis {
        XAxis::Sequence => {
            let label_width = 8.0;
            let count = (width / (label_width + 4.0)).max(1.0);
            let step = nice_integer((x1 - x0) / count);
            let mut position = (x0.max(0.0) / step).ceil() * step;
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
            let offset = i64::from(format::local(x0 as i64).offset().local_minus_utc());
            let first = ((x0 as i64 + offset) / step + 1) * step - offset;
            let mut at = first;
            while (at as f64) <= x1 {
                ticks.push((at as f64, format::time(at, pattern)));
                at += step;
            }
        }
    }
    let mut free_from = left;
    let mut previous: Option<String> = None;
    for (x, label) in ticks {
        let Some(column) = plot.column(x) else {
            continue;
        };
        let length = label.chars().count() as u16;
        let start = column
            .saturating_sub(length / 2)
            .clamp(left, right.saturating_sub(length));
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

/// The whole history in miniature, with the zoom window highlighted.
fn draw_overview(buffer: &mut Buffer, context: &Context, strip: Rect) {
    let app = context.app;
    let view = app.view();
    let (low, high) = app.full_x_range();
    let width = usize::from(strip.width);
    let mut peaks = vec![0.0f64; width];
    for (position, value) in view.values.iter().enumerate() {
        let Some(value) = value else { continue };
        let fraction = (app.x_of(position) - low) / (high - low);
        let column = ((fraction * width as f64) as usize).min(width.saturating_sub(1));
        peaks[column] = peaks[column].max(*value);
    }
    let top = peaks.iter().copied().fold(0.0, f64::max).max(1.0);
    let (start, end) = (app.viewport.start, app.viewport.end);
    for (column, peak) in peaks.iter().enumerate() {
        let x = strip.x + column as u16;
        let fraction = (column as f64 + 0.5) / width as f64;
        let inside = (start..=end).contains(&fraction);
        let level = if *peak > 0.0 {
            ((peak / top) * 7.0).round() as usize + 1
        } else {
            0
        };
        let symbol = if level == 0 {
            "▁"
        } else {
            lower_block(level)
        };
        let style = if inside {
            Style::new().fg(theme::metric(context.metric))
        } else {
            theme::muted()
        };
        put(buffer, x, strip.y, symbol, style);
    }
    let edge = |fraction: f64| {
        strip.x + ((fraction * width as f64) as u16).min(strip.width.saturating_sub(1))
    };
    put(
        buffer,
        edge(start),
        strip.y,
        "▕",
        Style::new().fg(theme::ACCENT),
    );
    put(
        buffer,
        edge(end),
        strip.y,
        "▏",
        Style::new().fg(theme::ACCENT),
    );
}

fn draw_crosshair(buffer: &mut Buffer, plot: &Plot, hover: Position) {
    for y in plot.area.top()..plot.area.bottom() {
        if widgets::is_blank(buffer, hover.x, y) {
            put(buffer, hover.x, y, "│", theme::muted());
        }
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
            format!("  {} (exit {})", rebuild.outcome().label(), rebuild.exit),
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

fn draw_tooltip(frame: &mut Frame, context: &Context, plot: &Plot, hover: Position, bounds: Rect) {
    let app = context.app;
    let Some(position) = app.nearest_visible(plot.x_at(hover.x)) else {
        return;
    };
    let view = app.view();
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
        Span::styled(
            format!(
                "  {} · {}",
                app.tool_name(rebuild.tool),
                format::ago(rebuild.started, app.now)
            ),
            theme::muted(),
        ),
    ])];
    if rebuild.succeeded() {
        for metric in Metric::ALL {
            lines.push(row(
                metric.label(),
                format::optional_duration(metric.value(rebuild)),
                Style::new().fg(theme::metric(metric)),
            ));
        }
        if let (Some(value), Some(summary)) =
            (view.values[position], app.analysis.summary(app.metric))
        {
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
            let rank = stats::percentile_rank(&app.analysis.sorted[app.metric.index()], value);
            lines.push(row(
                "percentile",
                format::ordinal((rank * 100.0).round() as u32),
                Style::new(),
            ));
        }
        if let Some(outlier) = view.outliers[position] {
            let text = match outlier.direction {
                Direction::Slow => "▲ unusually slow",
                Direction::Fast => "▼ unusually fast",
            };
            lines.push(row("", text.into(), Style::new().fg(theme::SLOWER)));
        }
    } else {
        lines.push(row(
            rebuild.outcome().label(),
            format!(
                "exit {} after {}",
                rebuild.exit,
                format::duration(f64::from(rebuild.seconds))
            ),
            Style::new().fg(theme::FAILED),
        ));
    }
    if let Some(facts) = app.logs.facts.get(rebuild.started) {
        if let Some(derivations) = facts.derivations {
            lines.push(row("derivations", derivations.to_string(), Style::new()));
        }
        if app.logs.facts.lock_changed(rebuild.started) {
            lines.push(row(
                "",
                "▿ first build after a lock update".into(),
                Style::new().fg(theme::LOCK),
            ));
        }
        if let (false, Some(error)) = (rebuild.succeeded(), facts.error.as_deref()) {
            let short: String = error.chars().take(44).collect();
            lines.push(row("reason", short, Style::new().fg(theme::FAILED)));
        }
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

    #[test]
    fn steps_hold_each_value_until_the_next() {
        assert_eq!(
            steps(vec![(0.0, 1.0), (2.0, 3.0), (5.0, 2.0)]),
            [(0.0, 1.0), (2.0, 1.0), (2.0, 3.0), (5.0, 3.0), (5.0, 2.0)]
        );
        assert!(steps(Vec::new()).is_empty());
    }

    #[test]
    fn reduction_keeps_extremes_per_column() {
        let points: Vec<(f64, f64)> = (0..1000)
            .map(|i| (i as f64, if i == 500 { 99.0 } else { (i % 7) as f64 }))
            .collect();
        let reduced = reduce(points.iter().copied(), 0.0, 999.0, 50);
        assert!(reduced.len() <= 200);
        assert!(reduced.iter().any(|p| p.1 == 99.0));
        assert_eq!(reduced.first(), points.first());
        assert_eq!(reduced.last(), points.last());
    }
}

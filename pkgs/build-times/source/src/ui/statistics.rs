//! Distribution, percentiles, weekly medians, per-tool breakdown and insights.

use super::{theme, title};
use crate::{
    analysis::Metric,
    app::App,
    format,
    stats::{self, Direction, Summary},
};
use ratatui::{
    Frame,
    layout::{Alignment, Constraint, Layout, Rect},
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{Bar, BarChart, BarGroup, Block, BorderType, Cell, Padding, Paragraph, Row, Table},
};

fn panel<'a>(name: impl Into<String>) -> Block<'a> {
    Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(theme::border())
        .title(title([Span::styled(name.into(), theme::title())]))
        .padding(Padding::horizontal(1))
}

pub fn draw(frame: &mut Frame, area: Rect, app: &App) {
    let tools = app.analysis.tools.len() as u16;
    let insights = insights(app);
    let lower = if area.width >= 90 {
        (tools + 4).max(insights.len() as u16 + 2)
    } else {
        insights.len() as u16 + 2
    };
    let [top, middle, bottom] = Layout::vertical([
        Constraint::Length(6),
        Constraint::Fill(1),
        Constraint::Length(lower),
    ])
    .areas(area);
    draw_percentiles(frame, top, app);
    if area.width >= 90 {
        let [left, right] =
            Layout::horizontal([Constraint::Percentage(45), Constraint::Percentage(55)])
                .areas(middle);
        draw_distribution(frame, left, app);
        draw_weeks(frame, right, app);
        let [left, right] =
            Layout::horizontal([Constraint::Percentage(45), Constraint::Percentage(55)])
                .areas(bottom);
        draw_tools(frame, left, app);
        frame.render_widget(Paragraph::new(insights).block(panel("Insights")), right);
    } else {
        draw_distribution(frame, middle, app);
        frame.render_widget(Paragraph::new(insights).block(panel("Insights")), bottom);
    }
}

fn right(text: String) -> Cell<'static> {
    Cell::from(Line::from(text).alignment(Alignment::Right))
}

fn draw_percentiles(frame: &mut Frame, area: Rect, app: &App) {
    let wide = area.width >= 100;
    let mut headings = vec![
        "", "n", "min", "p25", "p50", "p75", "p90", "p95", "max", "mean", "σ",
    ];
    if !wide {
        headings.retain(|h| !matches!(*h, "p25" | "p75" | "p95" | "σ"));
    }
    let header = Row::new(headings.iter().enumerate().map(|(i, h)| {
        let cell = if i == 0 {
            Cell::from(*h)
        } else {
            right((*h).to_owned())
        };
        cell.style(theme::muted().add_modifier(Modifier::BOLD))
    }));
    let rows = Metric::ALL.map(|metric| {
        let style = Style::new().fg(theme::metric(metric));
        let label = Cell::from(metric.label()).style(if metric == app.metric {
            style.add_modifier(Modifier::BOLD | Modifier::UNDERLINED)
        } else {
            style
        });
        let Some(s) = app.analysis.summary(metric) else {
            return Row::new([label, right("0".into())]);
        };
        let d = |v: f64| right(format::duration(v));
        let mut cells = vec![label, right(s.count.to_string()), d(s.min)];
        if wide {
            cells.push(d(s.p25));
        }
        cells.push(d(s.p50).style(theme::strong()));
        if wide {
            cells.push(d(s.p75));
        }
        cells.push(d(s.p90));
        if wide {
            cells.push(d(s.p95));
        }
        cells.extend([d(s.max), d(s.mean)]);
        if wide {
            cells.push(d(s.stddev));
        }
        Row::new(cells)
    });
    let mut widths = vec![Constraint::Length(11), Constraint::Length(6)];
    widths.extend(std::iter::repeat_n(
        Constraint::Length(8),
        headings.len() - 2,
    ));
    frame.render_widget(
        Table::new(rows, widths)
            .header(header)
            .column_spacing(1)
            .block(panel("Percentiles")),
        area,
    );
}

fn draw_distribution(frame: &mut Frame, area: Rect, app: &App) {
    let metric = app.metric;
    let block = panel(format!("Distribution · {}", metric.label()));
    let inner = block.inner(area);
    frame.render_widget(block, area);
    let bins = stats::histogram(&app.analysis.sorted, usize::from(inner.height).clamp(1, 14));
    let Some(most) = bins.iter().map(|b| b.count).max().filter(|m| *m > 0) else {
        frame.render_widget(Paragraph::new("No values").style(theme::muted()), inner);
        return;
    };
    let selected = app.selected_position().and_then(|p| app.analysis.values[p]);
    let median = app.analysis.summary(metric).map(|s| s.p50);
    let labels: Vec<String> = bins
        .iter()
        .map(|b| {
            format!(
                "{}–{}",
                format::axis_duration(b.low),
                format::axis_duration(b.high)
            )
        })
        .collect();
    let label_width = labels.iter().map(|l| l.chars().count()).max().unwrap_or(0);
    let count_width = most.to_string().len();
    let bar_width = usize::from(inner.width)
        .saturating_sub(label_width + count_width + 6)
        .max(1);
    let selected_bin = selected.and_then(|v| stats::bin_of(&bins, v));
    let median_bin = median.and_then(|v| stats::bin_of(&bins, v));
    let lines: Vec<Line> = bins
        .iter()
        .zip(labels)
        .enumerate()
        .map(|(index, (bin, label))| {
            let color = if selected_bin == Some(index) {
                theme::ACCENT
            } else {
                theme::metric(metric)
            };
            let mark = if median_bin == Some(index) { "p50" } else { "" };
            Line::from(vec![
                Span::styled(format!("{label:>label_width$} "), theme::muted()),
                Span::styled(
                    format!(
                        "{:<bar_width$}",
                        format::bar(bin.count as f64, most as f64, bar_width)
                    ),
                    Style::new().fg(color),
                ),
                Span::styled(format!(" {:>count_width$}", bin.count), theme::strong()),
                Span::styled(format!(" {mark}"), theme::muted()),
            ])
        })
        .collect();
    frame.render_widget(Paragraph::new(lines), inner);
}

fn draw_weeks(frame: &mut Frame, area: Rect, app: &App) {
    let metric = app.metric;
    let block = panel(format!("Weekly median · {}", metric.label()));
    let inner = block.inner(area);
    frame.render_widget(block, area);
    let weeks = &app.analysis.weeks;
    let bar_width = 5u16;
    let fits = usize::from(inner.width / (bar_width + 1)).max(1);
    let shown = &weeks[weeks.len().saturating_sub(fits)..];
    let this_week = shown.last().map(|w| w.monday);
    let bars: Vec<Bar> = shown
        .iter()
        .map(|week| {
            let value = week.median.unwrap_or(0.0);
            let color = if Some(week.monday) == this_week {
                theme::ACCENT
            } else {
                theme::metric(metric)
            };
            Bar::default()
                .value(value.round() as u64)
                .text_value(if week.count == 0 {
                    String::new()
                } else {
                    format::axis_duration(value)
                })
                .label(Line::from(week.label()))
                .style(Style::new().fg(color))
                .value_style(Style::new().fg(color).add_modifier(Modifier::REVERSED))
        })
        .collect();
    let chart = BarChart::default()
        .data(BarGroup::default().bars(&bars))
        .bar_width(bar_width)
        .bar_gap(1)
        .label_style(theme::muted());
    frame.render_widget(chart, inner);
}

fn draw_tools(frame: &mut Frame, area: Rect, app: &App) {
    let header = Row::new(
        [
            "tool",
            "runs",
            "ok",
            "p50 build",
            "p90 build",
            "p50 act",
            "act share",
        ]
        .into_iter()
        .enumerate()
        .map(|(i, h)| {
            if i == 0 {
                Cell::from(h)
            } else {
                right(h.to_owned())
            }
            .style(theme::muted().add_modifier(Modifier::BOLD))
        }),
    );
    let summary = |s: Option<&Summary>, f: fn(&Summary) -> f64| {
        right(s.map_or("—".to_owned(), |s| format::duration(f(s))))
    };
    let rows = app.analysis.tools.iter().map(|tool| {
        let ok = tool.succeeded as f64 / tool.attempts.max(1) as f64;
        Row::new([
            Cell::from(app.tool_name(tool.tool).to_owned()).style(theme::strong()),
            right(tool.attempts.to_string()),
            right(format!("{:.0}%", ok * 100.0)).style(if ok < 0.8 {
                Style::new().fg(theme::FAILED)
            } else {
                Style::new()
            }),
            summary(tool.build.as_ref(), |s| s.p50).style(Style::new().fg(theme::BUILD)),
            summary(tool.build.as_ref(), |s| s.p90),
            summary(tool.activation.as_ref(), |s| s.p50).style(Style::new().fg(theme::ACTIVATION)),
            right(
                tool.activation_share
                    .map_or("—".into(), |s| format!("{:.0}%", s * 100.0)),
            ),
        ])
    });
    let widths = [
        Constraint::Length(8),
        Constraint::Length(5),
        Constraint::Length(5),
        Constraint::Length(9),
        Constraint::Length(9),
        Constraint::Length(8),
        Constraint::Length(9),
    ];
    frame.render_widget(
        Table::new(rows, widths)
            .header(header)
            .column_spacing(1)
            .block(panel("By tool")),
        area,
    );
}

fn insights(app: &App) -> Vec<Line<'static>> {
    let analysis = &app.analysis;
    let metric = app.metric;
    let label = |text: &str| Span::styled(format!("{text:<10}"), theme::muted());
    let metric_name = metric.label();
    let mut lines = Vec::new();
    match analysis.trend {
        Some(trend) => {
            let ratio = trend.per_30_days;
            let words = format::trend(ratio);
            lines.push(Line::from(vec![
                label("trend"),
                Span::styled(words, theme::change(ratio)),
                Span::styled(
                    format!("  Theil–Sen, {} runs", trend.samples),
                    theme::muted(),
                ),
            ]));
        }
        None => lines.push(Line::from(vec![
            label("trend"),
            Span::styled(
                format!(
                    "needs {} runs over {} days",
                    stats::TREND_MIN_SAMPLES,
                    stats::TREND_MIN_DAYS
                ),
                theme::muted(),
            ),
        ])),
    }
    if let Some((ratio, window)) = analysis.recent {
        lines.push(Line::from(vec![
            label("recent"),
            Span::raw(format!("last {window} vs previous {window}: ")),
            Span::styled(format::change(ratio), theme::change(ratio)),
        ]));
    }
    let spent = |m: Metric| analysis.summary(m).map_or(0.0, |s| s.sum);
    lines.push(Line::from(vec![
        label("time"),
        Span::styled(
            format::duration(spent(Metric::Build)),
            Style::new().fg(theme::BUILD),
        ),
        Span::styled(" building · ", theme::muted()),
        Span::styled(
            format::duration(spent(Metric::Activation)),
            Style::new().fg(theme::ACTIVATION),
        ),
        Span::styled(" activating", theme::muted()),
    ]));
    let success = analysis.successful() as f64 / analysis.attempts.max(1) as f64;
    let mut outcome = vec![
        label("success"),
        Span::raw(format!(
            "{:.0}% ({} of {})",
            success * 100.0,
            analysis.successful(),
            analysis.attempts
        )),
    ];
    if analysis.failures > 0 {
        outcome.push(Span::styled(
            format!(
                " · {} lost to failures",
                format::duration(analysis.failed_seconds)
            ),
            Style::new().fg(theme::FAILED),
        ));
    }
    if analysis.updates > 0 {
        outcome.push(Span::styled(
            format!(" · {} update(s)", analysis.updates),
            theme::muted(),
        ));
    }
    lines.push(Line::from(outcome));
    let (slow, fast) = analysis
        .outliers
        .iter()
        .flatten()
        .fold((0, 0), |(s, f), o| match o.direction {
            Direction::Slow => (s + 1, f),
            Direction::Fast => (s, f + 1),
        });
    lines.push(Line::from(vec![
        label("outliers"),
        Span::raw(format!("{slow} slow, {fast} fast {metric_name}")),
        Span::styled("  o to visit", theme::muted()),
    ]));
    let diagnostics = &app.history.diagnostics;
    if diagnostics.malformed > 0 || diagnostics.orphan_activations > 0 {
        lines.push(Line::from(vec![
            label("records"),
            Span::styled(
                format!(
                    "{} malformed, {} unpaired activations",
                    diagnostics.malformed, diagnostics.orphan_activations
                ),
                theme::muted(),
            ),
        ]));
    }
    lines
}

//! Percentiles with confidence intervals, the distribution, calendar
//! buckets with their spread and time spent, per-tool figures, outcomes and
//! plain-language insights.

use super::{
    theme,
    widgets::{panel, put, right},
};
use crate::{
    analysis::{Bucket, Metric},
    app::App,
    format,
    history::Outcome,
    stats::{self, Direction},
};
use ratatui::{
    Frame,
    buffer::Buffer,
    layout::{Constraint, Layout, Rect},
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{Cell, Paragraph, Row, Table, Wrap},
};

pub fn draw(frame: &mut Frame, area: Rect, app: &App) {
    let insights = insights(app);
    let wide = area.width >= 100;
    let tools = app.analysis.tools.len() as u16;
    let lower = if wide {
        (tools + 6).max(insights.len() as u16 + 2)
    } else {
        insights.len() as u16 + 2
    }
    .min(area.height / 2);
    let [top, middle, bottom] = Layout::vertical([
        Constraint::Length(6),
        Constraint::Fill(1),
        Constraint::Length(lower),
    ])
    .areas(area);
    draw_percentiles(frame, top, app);
    if wide {
        let split = [
            Constraint::Length((area.width * 2 / 5).max(66).min(area.width / 2)),
            Constraint::Fill(1),
        ];
        let [left, right] = Layout::horizontal(split).areas(middle);
        draw_distribution(frame, left, app);
        draw_calendar(frame, right, app);
        let [left, right] = Layout::horizontal(split).areas(bottom);
        draw_tools(frame, left, app);
        frame.render_widget(
            Paragraph::new(insights)
                .wrap(Wrap { trim: false })
                .block(panel("Insights")),
            right,
        );
    } else {
        let [left, right] =
            Layout::vertical([Constraint::Percentage(50), Constraint::Percentage(50)])
                .areas(middle);
        draw_distribution(frame, left, app);
        draw_calendar(frame, right, app);
        frame.render_widget(
            Paragraph::new(insights)
                .wrap(Wrap { trim: false })
                .block(panel("Insights")),
            bottom,
        );
    }
}

fn draw_percentiles(frame: &mut Frame, area: Rect, app: &App) {
    let wide = area.width >= 110;
    let mut headings = vec![
        "", "n", "min", "p25", "p50", "95% CI", "p75", "p90", "p95", "max", "mean", "σ",
    ];
    if !wide {
        headings.retain(|h| !matches!(*h, "p25" | "p75" | "p95" | "σ" | "95% CI"));
    }
    let header = Row::new(headings.iter().enumerate().map(|(i, h)| {
        let cell = if i == 0 { Cell::from(*h) } else { right(*h) };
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
            return Row::new([label, right("0")]);
        };
        let d = |v: f64| right(format::duration(v));
        let mut cells = vec![label, right(s.count.to_string()), d(s.min)];
        if wide {
            cells.push(d(s.p25));
        }
        cells.push(d(s.p50).style(theme::strong()));
        if wide {
            let ci = app.analysis.median_ci[metric.index()].map_or_else(
                || "—".to_owned(),
                |(low, high)| {
                    format!(
                        "{}–{}",
                        format::axis_duration(low),
                        format::axis_duration(high)
                    )
                },
            );
            cells.push(right(ci).style(theme::muted()));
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
    let widths: Vec<Constraint> = headings
        .iter()
        .map(|h| match *h {
            "" => Constraint::Length(11),
            "n" => Constraint::Length(5),
            "95% CI" => Constraint::Length(12),
            _ => Constraint::Length(8),
        })
        .collect();
    frame.render_widget(
        Table::new(rows, widths)
            .header(header)
            .column_spacing(1)
            .block(panel("Percentiles · successful rebuilds")),
        area,
    );
}

fn draw_distribution(frame: &mut Frame, area: Rect, app: &App) {
    let metric = app.metric;
    let sorted = &app.analysis.sorted[metric.index()];
    let spread_out = sorted
        .first()
        .zip(sorted.last())
        .is_some_and(|(low, high)| *high / low.max(1.0) > 20.0);
    let block = panel(format!(
        "Distribution · {}{}",
        metric.label(),
        if spread_out { " · log bins" } else { "" }
    ));
    let inner = block.inner(area);
    frame.render_widget(block, area);
    let rows = usize::from(inner.height).clamp(1, 16);
    let bins = if spread_out {
        stats::log_histogram(sorted, rows)
    } else {
        stats::histogram(sorted, rows)
    };
    let Some(most) = bins.iter().map(|b| b.count).max().filter(|m| *m > 0) else {
        frame.render_widget(Paragraph::new("No values").style(theme::muted()), inner);
        return;
    };
    let selected = app.selected_position().and_then(|p| app.view().values[p]);
    let summary = app.analysis.summary(metric);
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
        .saturating_sub(label_width + count_width + 8)
        .max(1);
    let selected_bin = selected.and_then(|v| stats::bin_of(&bins, v));
    let marks: Vec<(Option<usize>, &str)> = vec![
        (summary.and_then(|s| stats::bin_of(&bins, s.p50)), "p50"),
        (summary.and_then(|s| stats::bin_of(&bins, s.p90)), "p90"),
    ];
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
            let mark = marks
                .iter()
                .filter(|(bin, _)| *bin == Some(index))
                .map(|(_, name)| *name)
                .collect::<Vec<_>>()
                .join(" ");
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

/// Per day, week or month: the middle half of the durations as a box with
/// the median through it, and underneath the runs and the time spent.
fn draw_calendar(frame: &mut Frame, area: Rect, app: &App) {
    let metric = app.metric;
    let granularity = app.analysis.granularity;
    let block = panel(format!(
        "{} {} · median and middle half",
        granularity.adjective(),
        metric.label()
    ));
    let inner = block.inner(area);
    frame.render_widget(block, area);
    let buckets = &app.view().buckets;
    if buckets.is_empty() || inner.height < 6 || inner.width < 16 {
        return;
    }
    let names: Vec<String> = buckets.iter().map(|b| granularity.name(b.start)).collect();
    let column = names
        .iter()
        .map(|n| n.chars().count())
        .max()
        .unwrap_or(3)
        .max(4) as u16
        + 1;
    let gutter = 6u16;
    let fits = usize::from((inner.width - gutter) / column).max(1);
    let shown = &buckets[buckets.len().saturating_sub(fits)..];
    let names = &names[names.len() - shown.len()..];
    let chart = Rect::new(
        inner.x + gutter,
        inner.y,
        inner.width - gutter,
        inner.height - 3,
    );
    let top = shown
        .iter()
        .filter_map(|b| b.quartiles.map(|q| q[2]))
        .fold(1.0, f64::max)
        * 1.08;
    let step = stats::duration_step(top, usize::from(chart.height / 2).max(1));
    let top = (top / step).ceil() * step;
    let row_of = |seconds: f64| -> u16 {
        let fraction = (seconds / top).clamp(0.0, 1.0);
        chart.bottom() - 1 - (fraction * f64::from(chart.height - 1)).round() as u16
    };
    let buffer = frame.buffer_mut();
    for y in chart.top()..chart.bottom() {
        put(buffer, inner.x + gutter - 1, y, "│", theme::muted());
    }
    let mut tick = 0.0;
    while tick <= top + 1e-9 {
        let y = row_of(tick);
        let label = format::axis_duration(tick);
        buffer.set_string(
            inner.x + gutter - 1 - label.chars().count() as u16,
            y,
            &label,
            theme::muted(),
        );
        put(buffer, inner.x + gutter - 1, y, "┤", theme::muted());
        tick += step;
    }
    let current = shown.len() - 1;
    for (index, (bucket, name)) in shown.iter().zip(names).enumerate() {
        let x = chart.x + index as u16 * column;
        let width = column - 1;
        let color = if index == current {
            theme::ACCENT
        } else {
            theme::metric(metric)
        };
        draw_bucket(buffer, bucket, x, width, &row_of, color);
        let label_style = if index == current {
            theme::strong()
        } else {
            theme::muted()
        };
        buffer.set_stringn(x, chart.bottom(), name, usize::from(column), label_style);
        let runs = if bucket.failures > 0 {
            format!("{}✗{}", bucket.runs - bucket.failures, bucket.failures)
        } else {
            bucket.runs.to_string()
        };
        let runs_style = if bucket.failures > 0 {
            Style::new().fg(theme::FAILED)
        } else {
            theme::muted()
        };
        buffer.set_stringn(x, chart.bottom() + 1, runs, usize::from(width), runs_style);
        if bucket.spent() > 0.0 {
            buffer.set_stringn(
                x,
                chart.bottom() + 2,
                format::compact(bucket.spent()),
                usize::from(width),
                theme::muted(),
            );
        }
    }
    buffer.set_string(inner.x, chart.bottom() + 1, "runs", theme::muted());
    buffer.set_string(inner.x, chart.bottom() + 2, "spent", theme::muted());
}

fn draw_bucket(
    buffer: &mut Buffer,
    bucket: &Bucket,
    x: u16,
    width: u16,
    row_of: &impl Fn(f64) -> u16,
    color: ratatui::style::Color,
) {
    let Some([q1, median, q3]) = bucket.quartiles else {
        if bucket.runs == 0 {
            put(buffer, x + width / 2, row_of(0.0), "·", theme::muted());
        }
        return;
    };
    let (high, low) = (row_of(q3), row_of(q1));
    for y in high..=low {
        for dx in 0..width {
            put(
                buffer,
                x + dx,
                y,
                "█",
                Style::new().fg(color).add_modifier(Modifier::DIM),
            );
        }
    }
    for dx in 0..width {
        put(
            buffer,
            x + dx,
            row_of(median),
            "━",
            Style::new().fg(color).add_modifier(Modifier::BOLD),
        );
    }
}

fn draw_tools(frame: &mut Frame, area: Rect, app: &App) {
    let block = panel("By tool · outcomes");
    let inner = block.inner(area);
    frame.render_widget(block, area);
    // Narrow panels drop the 90th percentile and the activation share.
    let full = inner.width >= 62;
    let mut headings = vec![
        "tool",
        "runs",
        "ok",
        "p50 build",
        "p90 build",
        "p50 act",
        "act share",
    ];
    let mut widths = vec![8u16, 5, 5, 9, 9, 8, 9];
    if !full {
        for drop in ["act share", "p90 build"] {
            let index = headings.iter().position(|h| *h == drop).unwrap_or(0);
            headings.remove(index);
            widths.remove(index);
        }
    }
    let header = Row::new(headings.iter().enumerate().map(|(i, h)| {
        if i == 0 { Cell::from(*h) } else { right(*h) }
            .style(theme::muted().add_modifier(Modifier::BOLD))
    }));
    let summary = |s: Option<&stats::Summary>, f: fn(&stats::Summary) -> f64| {
        right(s.map_or("—".to_owned(), |s| format::duration(f(s))))
    };
    let rows: Vec<Row> = app
        .analysis
        .tools
        .iter()
        .map(|tool| {
            let ok = tool.succeeded as f64 / tool.attempts.max(1) as f64;
            let mut cells = vec![
                Cell::from(app.tool_name(tool.tool).to_owned()).style(theme::strong()),
                right(tool.attempts.to_string()),
                right(format!("{:.0}%", ok * 100.0)).style(if ok < 0.8 {
                    Style::new().fg(theme::FAILED)
                } else {
                    Style::new()
                }),
                summary(tool.build.as_ref(), |s| s.p50).style(Style::new().fg(theme::BUILD)),
            ];
            if full {
                cells.push(summary(tool.build.as_ref(), |s| s.p90));
            }
            cells.push(
                summary(tool.activation.as_ref(), |s| s.p50)
                    .style(Style::new().fg(theme::ACTIVATION)),
            );
            if full {
                cells.push(right(
                    tool.activation_share
                        .map_or("—".into(), |s| format!("{:.0}%", s * 100.0)),
                ));
            }
            Row::new(cells)
        })
        .collect();
    let table_height = (rows.len() as u16 + 1).min(inner.height);
    let widths: Vec<Constraint> = widths.into_iter().map(Constraint::Length).collect();
    frame.render_widget(
        Table::new(rows, widths).header(header).column_spacing(1),
        Rect::new(inner.x, inner.y, inner.width, table_height),
    );
    let counts = &app.analysis.counts;
    let mut outcome = vec![Span::styled(
        format!("✓ {} ok", counts.succeeded),
        Style::new().fg(theme::FASTER),
    )];
    for (kind, (symbol, count)) in Outcome::FAILURES.iter().zip([
        ("✗", counts.failed[0]),
        ("⊘", counts.failed[1]),
        ("☠", counts.failed[2]),
    ]) {
        if count > 0 {
            outcome.push(Span::styled(
                format!("  {symbol} {count} {}", kind.label()),
                Style::new().fg(if *kind == Outcome::Interrupted {
                    theme::ACCENT
                } else {
                    theme::FAILED
                }),
            ));
        }
    }
    let mut lines = vec![Line::from(""), Line::from(outcome)];
    if counts.failures() > 0 {
        let mut lost = vec![Span::styled(
            format!(
                "{} lost to failed runs",
                format::duration(counts.failed_seconds)
            ),
            theme::muted(),
        )];
        if counts.failed_activations > 0 {
            lost.push(Span::styled(
                format!(
                    " · {}",
                    format::count(counts.failed_activations, "failed activation")
                ),
                theme::muted(),
            ));
        }
        lines.push(Line::from(lost));
    }
    let below = Rect::new(
        inner.x,
        inner.y + table_height,
        inner.width,
        inner.height.saturating_sub(table_height),
    );
    frame.render_widget(Paragraph::new(lines), below);
}

fn insights(app: &App) -> Vec<Line<'static>> {
    let analysis = &app.analysis;
    let view = app.view();
    let metric = app.metric;
    let label = |text: &str| Span::styled(format!("{text:<12}"), theme::muted());
    let mut lines = Vec::new();
    if let (Some(summary), Some((low, high))) =
        (analysis.summary(metric), analysis.median_ci[metric.index()])
    {
        lines.push(Line::from(vec![
            label("typical"),
            Span::styled(format::duration(summary.p50), theme::strong()),
            Span::styled(
                format!(
                    " {} (95% CI {}–{})",
                    metric.label(),
                    format::duration(low),
                    format::duration(high)
                ),
                theme::muted(),
            ),
        ]));
    }
    match view.trend {
        Some(trend) => lines.push(Line::from(vec![
            label("trend"),
            Span::styled(
                format::trend(trend.per_30_days),
                theme::change(trend.per_30_days),
            ),
            Span::styled(
                format!("  Theil–Sen over {} runs", trend.samples),
                theme::muted(),
            ),
        ])),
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
    if let Some((ratio, window)) = view.recent {
        lines.push(Line::from(vec![
            label("recent"),
            Span::raw(format!("last {window} vs previous {window}: ")),
            Span::styled(format::change(ratio), theme::change(ratio)),
        ]));
    }
    if let [.., before, last] = view.levels.as_slice() {
        let when = format::time(app.rebuild_at(last.start).started, "%d %b");
        let ratio = last.median / before.median.max(1.0) - 1.0;
        lines.push(Line::from(vec![
            label("shift"),
            Span::raw(format!(
                "since {when}: {} → {} ",
                format::duration(before.median),
                format::duration(last.median)
            )),
            Span::styled(format::change(ratio), theme::change(ratio)),
            Span::styled(
                format!("  {} levels; w shows them", view.levels.len()),
                theme::muted(),
            ),
        ]));
    }
    if let Some(effect) = analysis.lock_effect {
        let ratio = effect.after_update.p50 / effect.otherwise.p50.max(1.0);
        lines.push(Line::from(vec![
            label("lock"),
            Span::raw(format!(
                "builds after a flake.lock update take {} vs {} ",
                format::duration(effect.after_update.p50),
                format::duration(effect.otherwise.p50)
            )),
            Span::styled(format!("({ratio:.1}×)"), theme::change(ratio - 1.0)),
        ]));
    }
    if let Some(model) = analysis.derivations {
        lines.push(Line::from(vec![
            label("derivations"),
            Span::raw(format!(
                "≈ {:.1}s per derivation built",
                model.seconds_per_derivation
            )),
            Span::styled(
                format!("  ρ {:.2} over {} builds", model.rho, model.samples),
                theme::muted(),
            ),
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
    let (slow, fast) = view
        .outliers
        .iter()
        .flatten()
        .fold((0, 0), |(s, f), o| match o.direction {
            Direction::Slow => (s + 1, f),
            Direction::Fast => (s, f + 1),
        });
    lines.push(Line::from(vec![
        label("outliers"),
        Span::raw(format!("{slow} slow, {fast} fast {}", metric.label())),
        Span::styled("  o visits them", theme::muted()),
    ]));
    let diagnostics = &app.history.diagnostics;
    if diagnostics.malformed > 0 || diagnostics.orphan_activations > 0 {
        lines.push(Line::from(vec![
            label("records"),
            Span::styled(
                format!(
                    "{}, {}",
                    format::count(diagnostics.malformed, "malformed line"),
                    format::count(diagnostics.orphan_activations, "unpaired activation")
                ),
                theme::muted(),
            ),
        ]));
    }
    lines
}

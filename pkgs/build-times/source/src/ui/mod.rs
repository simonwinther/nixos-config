//! Draws the application state. Drawing only reads the state; what it lays
//! out is returned as [`Hits`] for mouse input and scrolling.

mod chart;
mod compare;
mod detail;
mod overlay;
mod statistics;
mod table;
pub mod theme;
mod widgets;

use crate::{
    analysis::Period,
    app::{Action, App, Hits, Level, Tab, key_for},
    format,
};
use ratatui::{
    Frame,
    layout::{Alignment, Constraint, Layout, Margin, Position, Rect},
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{Paragraph, Wrap},
};
use widgets::SpanRow;

const MIN_WIDTH: u16 = 44;
const MIN_HEIGHT: u16 = 14;
/// Wide enough for the chart, table and a detail column side by side.
const DETAIL_WIDTH: u16 = 116;
const DETAIL_COLUMN: u16 = 40;

/// Draws a frame and applies what it laid out.
pub fn render(frame: &mut Frame, app: &mut App) {
    let hits = draw(frame, app);
    if app.absorb(hits) {
        frame.buffer_mut().reset();
        let hits = draw(frame, app);
        app.absorb(hits);
    }
}

pub fn draw(frame: &mut Frame, app: &App) -> Hits {
    let mut hits = Hits {
        table_offset: app.table_offset,
        ..Hits::default()
    };
    let area = frame.area();
    if area.width < MIN_WIDTH || area.height < MIN_HEIGHT {
        let text = format!(
            "Terminal too small ({}×{}); build-times needs {MIN_WIDTH}×{MIN_HEIGHT}.",
            area.width, area.height
        );
        let y = area.height / 2;
        let message = Paragraph::new(text)
            .alignment(Alignment::Center)
            .wrap(Wrap { trim: true })
            .style(theme::muted());
        frame.render_widget(
            message,
            Rect::new(0, y.saturating_sub(1), area.width, 3).intersection(area),
        );
        return hits;
    }
    let area = area.inner(Margin::new(1, 0));
    let [header, chips, kpis, body, footer] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Fill(1),
        Constraint::Length(1),
    ])
    .areas(area);
    draw_header(frame, header, app, &mut hits);
    draw_chips(frame, chips, app, &mut hits);
    draw_kpis(frame, kpis, app);
    if app.is_empty() && app.tab != Tab::Compare {
        draw_empty(frame, body, app);
    } else {
        match app.tab {
            Tab::Timeline => draw_timeline(frame, body, app, &mut hits),
            Tab::Statistics => statistics::draw(frame, body, app),
            Tab::Compare => compare::draw(frame, body, app),
        }
    }
    draw_footer(frame, footer, app);
    overlay::draw(frame, app, &mut hits);
    hits
}

fn draw_timeline(frame: &mut Frame, area: Rect, app: &App, hits: &mut Hits) {
    let (main, side) = if area.width >= DETAIL_WIDTH {
        let [main, side] =
            Layout::horizontal([Constraint::Fill(1), Constraint::Length(DETAIL_COLUMN)])
                .spacing(1)
                .areas(area);
        (main, Some(side))
    } else {
        (area, None)
    };
    let [chart_area, table_area] =
        Layout::vertical([Constraint::Percentage(56), Constraint::Min(6)]).areas(main);
    chart::draw(frame, chart_area, app, hits, side.is_none());
    table::draw(frame, table_area, app, hits);
    if let Some(side) = side {
        detail::draw(frame, side, app);
    }
}

fn draw_header(frame: &mut Frame, area: Rect, app: &App, hits: &mut Hits) {
    let tabs: Vec<(Vec<Span>, Action)> = Tab::ALL
        .iter()
        .enumerate()
        .map(|(i, tab)| {
            let active = *tab == app.tab;
            let style = if active {
                Style::new()
                    .fg(theme::ACCENT)
                    .add_modifier(Modifier::BOLD | Modifier::REVERSED)
            } else {
                theme::muted()
            };
            (
                vec![
                    Span::styled(format!(" {} {} ", i + 1, tab.label()), style),
                    Span::raw(" "),
                ],
                Action::ShowTab(*tab),
            )
        })
        .collect();
    let help = vec![
        Span::styled(" ? ", theme::key()),
        Span::styled("help", theme::muted()),
    ];
    let tabs_width: u16 =
        tabs.iter().map(|(s, _)| SpanRow::width(s)).sum::<u16>() + SpanRow::width(&help);
    let mut row = SpanRow::new(area);
    row.push(
        vec![Span::styled(
            " ▍build-times ",
            Style::new().fg(theme::ACCENT).add_modifier(Modifier::BOLD),
        )],
        None,
    );
    let mut status = Vec::new();
    if app.busy() {
        status.push(Span::styled("◌ reading logs  ", theme::muted()));
    }
    if let Some(name) = app.path.file_name() {
        status.push(Span::styled(
            name.to_string_lossy().into_owned(),
            theme::muted(),
        ));
    }
    if SpanRow::width(&status) + tabs_width + 2 < row.remaining() {
        row.push(status, None);
    }
    row.pad_to_right(tabs_width);
    for (spans, action) in tabs {
        row.push(spans, Some((&mut hits.buttons, action)));
    }
    row.push(help, Some((&mut hits.buttons, Action::Help)));
    frame.render_widget(Paragraph::new(row.line()), area);
}

fn chip<'a>(action: Action, label: &'a str, value: String, style: Style) -> Vec<Span<'a>> {
    let key = key_for(action).map_or_else(String::new, |k| k.label());
    vec![
        Span::styled(key, theme::key()),
        Span::styled(format!(" {label} "), theme::muted()),
        Span::styled(value, style.add_modifier(Modifier::BOLD)),
        Span::raw("  "),
    ]
}

fn draw_chips(frame: &mut Frame, area: Rect, app: &App, hits: &mut Hits) {
    let tool = app
        .filter
        .tool
        .map_or_else(|| "all".to_owned(), |t| app.tool_name(t).to_owned());
    let period = match app.filter.period {
        Period::All => "all".to_owned(),
        other => other.label(),
    };
    let arrow = if app.descending { "↓" } else { "↑" };
    let mut chips = vec![
        (
            chip(
                Action::CycleMetric,
                "metric",
                app.metric.label().to_owned(),
                Style::new().fg(theme::metric(app.metric)),
            ),
            Action::CycleMetric,
        ),
        (
            chip(Action::CycleTool, "tool", tool, Style::new()),
            Action::CycleTool,
        ),
        (
            chip(Action::CyclePeriod, "period", period, Style::new()),
            Action::CyclePeriod,
        ),
        (
            chip(
                Action::ToggleFailed,
                "failed",
                if app.filter.include_failed {
                    "shown"
                } else {
                    "hidden"
                }
                .to_owned(),
                Style::new(),
            ),
            Action::ToggleFailed,
        ),
        (
            chip(
                Action::CycleSort,
                "sort",
                format!("{} {arrow}", app.sort.label()),
                Style::new(),
            ),
            Action::CycleSort,
        ),
        (
            chip(
                Action::NextSmoother,
                "trend",
                app.smoother().label(),
                Style::new().fg(theme::TREND),
            ),
            Action::NextSmoother,
        ),
        (
            chip(
                Action::CycleChart,
                "chart",
                app.style.label().to_owned(),
                Style::new(),
            ),
            Action::CycleChart,
        ),
    ];
    if !app.filter.query.is_empty() {
        chips.insert(
            0,
            (
                chip(
                    Action::Filter,
                    "filter",
                    app.filter.query.text().to_owned(),
                    Style::new().fg(theme::ACCENT),
                ),
                Action::Filter,
            ),
        );
    }
    let mut row = SpanRow::new(area);
    for (spans, action) in chips {
        if !row.push(spans, Some((&mut hits.buttons, action))) {
            break;
        }
    }
    frame.render_widget(Paragraph::new(row.line()), area);
}

fn kpi<'a>(label: &'a str, value: String, style: Style) -> Vec<Span<'a>> {
    vec![
        Span::styled(format!("{label} "), theme::muted()),
        Span::styled(value, style.add_modifier(Modifier::BOLD)),
        Span::raw("   "),
    ]
}

fn draw_kpis(frame: &mut Frame, area: Rect, app: &App) {
    let analysis = &app.analysis;
    let view = app.view();
    let mut groups: Vec<Vec<Span>> = Vec::new();
    let mut count = vec![Span::styled(
        format!("{} ok", analysis.successful()),
        theme::strong(),
    )];
    let failures = analysis.counts.failures();
    if failures > 0 {
        count.push(Span::styled(
            format!(" · {failures} failed"),
            Style::new().fg(theme::FAILED),
        ));
    }
    count.push(Span::raw("   "));
    groups.push(count);
    if let Some(summary) = analysis.summary(app.metric) {
        let mut median = kpi("p50", format::duration(summary.p50), Style::new());
        if let Some((low, high)) = analysis.median_ci[app.metric.index()] {
            // The 95% interval, which is rarely symmetric for durations.
            median.insert(
                2,
                Span::styled(
                    format!(" {}–{}", format::compact(low), format::compact(high)),
                    theme::muted(),
                ),
            );
        }
        groups.push(median);
        groups.push(kpi("p90", format::duration(summary.p90), Style::new()));
        if let Some((_, last)) = view.last {
            let ratio = last / summary.p50 - 1.0;
            let mut spans = kpi("last", format::duration(last), Style::new());
            spans.insert(
                2,
                Span::styled(format!(" {}", format::change(ratio)), theme::change(ratio)),
            );
            groups.push(spans);
        }
        if let Some(trend) = view.trend {
            let arrow = if trend.per_30_days > 0.05 {
                "↗"
            } else if trend.per_30_days < -0.05 {
                "↘"
            } else {
                "→"
            };
            groups.push(kpi(
                "trend",
                format!("{arrow} {}/30d", format::change(trend.per_30_days)),
                theme::change(trend.per_30_days),
            ));
        }
        if view.outlier_count > 0 {
            groups.push(kpi(
                "outliers",
                view.outlier_count.to_string(),
                Style::new().fg(theme::SLOWER),
            ));
        }
        let mut tail: Vec<f64> = view
            .values
            .iter()
            .rev()
            .flatten()
            .take(24)
            .copied()
            .collect();
        tail.reverse();
        if tail.len() > 2 {
            groups.push(vec![Span::styled(
                format::sparkline(&tail),
                Style::new().fg(theme::metric(app.metric)),
            )]);
        }
    }
    let mut row = SpanRow::new(area);
    for group in groups {
        if !row.push(group, None) {
            break;
        }
    }
    frame.render_widget(Paragraph::new(row.line()), area);
}

fn draw_empty(frame: &mut Frame, area: Rect, app: &App) {
    let tool = app
        .filter
        .tool
        .map_or("any tool".to_owned(), |t| app.tool_name(t).to_owned());
    let mut scope = format!("{tool} · {}", app.filter.period.label());
    if !app.filter.query.is_empty() {
        scope += &format!(" · /{}", app.filter.query.text());
    }
    let hint = |key: &'static str, text: &'static str| {
        [
            Span::styled(key, theme::key()),
            Span::styled(text, theme::muted()),
        ]
    };
    let mut keys: Vec<Span> = Vec::new();
    for (key, text) in [
        ("f", " tool   "),
        ("p", " period   "),
        ("x", " failed   "),
        ("Esc", " clear filter"),
    ] {
        keys.extend(hint(key, text));
    }
    let lines = vec![
        Line::from(""),
        Line::styled("No rebuilds match this view", theme::strong()),
        Line::styled(scope, theme::muted()),
        Line::from(""),
        Line::from(keys),
    ];
    let y = area.y + area.height.saturating_sub(lines.len() as u16) / 2;
    frame.render_widget(
        Paragraph::new(lines).alignment(Alignment::Center),
        Rect::new(area.x, y, area.width, area.bottom() - y),
    );
}

fn draw_footer(frame: &mut Frame, area: Rect, app: &App) {
    if let Some(filtering) = &app.filtering {
        let prompt = &filtering.prompt;
        let shown = format::count(app.analysis.rows.len(), "rebuild");
        let line = Line::from(vec![
            Span::styled("/", theme::key()),
            Span::styled(prompt.text.clone(), theme::strong()),
            Span::raw(" "),
            Span::styled(
                format!("  {shown} · ⏎ keep · Esc cancel · ? for syntax"),
                theme::muted(),
            ),
        ]);
        frame.render_widget(Paragraph::new(line), area);
        let column = area.x + 1 + prompt.cursor_column() as u16;
        if column < area.right() {
            frame.set_cursor_position(Position::new(column, area.y));
        }
        return;
    }
    let line = if let Some(status) = &app.status {
        let style = match status.level {
            Level::Info => Style::new().fg(theme::ACCENT),
            Level::Error => Style::new().fg(theme::FAILED),
        };
        Line::styled(status.text.clone(), style)
    } else {
        let hints: &[(Action, &str)] = match app.tab {
            Tab::Timeline => &[
                (Action::Down(1), "select"),
                (Action::Previous, "by time"),
                (Action::Filter, "filter"),
                (Action::ZoomIn, "zoom"),
                (Action::CycleChart, "chart"),
                (Action::Inspect, "details"),
                (Action::OpenLog, "log"),
                (Action::TogglePin, "baseline"),
                (Action::NextOutlier, "outlier"),
                (Action::NextFailure, "failure"),
                (Action::Help, "help"),
                (Action::Quit, "quit"),
            ],
            Tab::Statistics => &[
                (Action::CycleMetric, "metric"),
                (Action::CycleTool, "tool"),
                (Action::CyclePeriod, "period"),
                (Action::Filter, "filter"),
                (Action::Down(1), "select"),
                (Action::NextTab, "next tab"),
                (Action::Help, "help"),
                (Action::Quit, "quit"),
            ],
            Tab::Compare => &[
                (Action::CycleVersus, "comparison"),
                (Action::TogglePin, "baseline"),
                (Action::CycleMetric, "metric"),
                (Action::Filter, "filter"),
                (Action::NextTab, "next tab"),
                (Action::Help, "help"),
                (Action::Quit, "quit"),
            ],
        };
        let mut row = SpanRow::new(area);
        for (action, label) in hints {
            let key = key_for(*action).map_or_else(String::new, |k| k.label());
            let spans = vec![
                Span::styled(key, theme::key()),
                Span::styled(format!(" {label}  "), theme::muted()),
            ];
            if !row.push(spans, None) {
                break;
            }
        }
        row.line()
    };
    frame.render_widget(Paragraph::new(line), area);
}

#[cfg(test)]
mod tests;

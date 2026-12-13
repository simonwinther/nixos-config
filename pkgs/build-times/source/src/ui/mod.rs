//! Draws the application state. Drawing also records the screen areas that
//! mouse input is tested against.

mod chart;
mod detail;
mod overlay;
mod statistics;
mod table;
pub mod theme;

use crate::{
    analysis::Period,
    app::{Action, App, Hits, Level, SortKey, Tab},
    format,
};
use ratatui::{
    Frame,
    layout::{Alignment, Constraint, Layout, Margin, Rect},
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{Paragraph, Wrap},
};

const MIN_WIDTH: u16 = 44;
const MIN_HEIGHT: u16 = 14;
/// Wide enough for the chart, table and a detail column side by side.
const DETAIL_WIDTH: u16 = 112;

pub fn draw(frame: &mut Frame, app: &mut App) {
    app.hits = Hits::default();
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
        return;
    }
    let area = area.inner(Margin::new(1, 0));
    let [title, chips, kpis, body, footer] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Fill(1),
        Constraint::Length(1),
    ])
    .areas(area);
    draw_title(frame, title, app);
    draw_chips(frame, chips, app);
    draw_kpis(frame, kpis, app);
    if app.is_empty() {
        draw_empty(frame, body, app);
    } else {
        match app.tab {
            Tab::Timeline => draw_timeline(frame, body, app),
            Tab::Statistics => statistics::draw(frame, body, app),
        }
    }
    draw_footer(frame, footer, app);
    overlay::draw(frame, app);
}

fn draw_timeline(frame: &mut Frame, area: Rect, app: &mut App) {
    let (main, side) = if area.width >= DETAIL_WIDTH {
        let [main, side] = Layout::horizontal([Constraint::Fill(1), Constraint::Length(38)])
            .spacing(1)
            .areas(area);
        (main, Some(side))
    } else {
        (area, None)
    };
    let [chart_area, table_area] =
        Layout::vertical([Constraint::Percentage(55), Constraint::Min(6)]).areas(main);
    chart::draw(frame, chart_area, app, side.is_none());
    table::draw(frame, table_area, app);
    if let Some(side) = side {
        detail::draw(frame, side, app);
    }
}

/// Lays out spans left to right, registering clickable ones.
struct Row<'a> {
    spans: Vec<Span<'a>>,
    x: u16,
    area: Rect,
}

impl<'a> Row<'a> {
    fn new(area: Rect) -> Self {
        Self {
            spans: Vec::new(),
            x: area.x,
            area,
        }
    }

    fn width(spans: &[Span]) -> u16 {
        spans.iter().map(|s| s.width() as u16).sum()
    }

    /// Adds the spans if they fit; returns whether they did.
    fn push(&mut self, spans: Vec<Span<'a>>, hits: Option<(&mut Hits, Action)>) -> bool {
        let width = Self::width(&spans);
        if self.x + width > self.area.right() {
            return false;
        }
        if let Some((hits, action)) = hits {
            hits.buttons
                .push((Rect::new(self.x, self.area.y, width, 1), action));
        }
        self.x += width;
        self.spans.extend(spans);
        true
    }

    fn line(self) -> Line<'a> {
        Line::from(self.spans)
    }
}

fn draw_title(frame: &mut Frame, area: Rect, app: &mut App) {
    let mut tabs: Vec<(Vec<Span>, Action)> = Tab::ALL
        .iter()
        .enumerate()
        .map(|(i, tab)| {
            let style = if *tab == app.tab {
                Style::new()
                    .fg(theme::ACCENT)
                    .add_modifier(Modifier::BOLD | Modifier::UNDERLINED)
            } else {
                theme::muted()
            };
            (
                vec![
                    Span::styled(format!("{} ", i + 1), theme::muted()),
                    Span::styled(tab.label(), style),
                    Span::raw("   "),
                ],
                Action::ShowTab(*tab),
            )
        })
        .collect();
    tabs.push((vec![Span::styled("? help", theme::muted())], Action::Help));
    let tabs_width: u16 = tabs.iter().map(|(s, _)| Row::width(s)).sum();
    let mut row = Row::new(area);
    row.push(
        vec![Span::styled(
            " NixOS build times ",
            Style::new()
                .fg(theme::ACCENT)
                .add_modifier(Modifier::BOLD | Modifier::REVERSED),
        )],
        None,
    );
    let file = app
        .path
        .file_name()
        .map_or_else(String::new, |name| format!("  {}", name.to_string_lossy()));
    if row.x + Row::width(&[Span::raw(&file)]) + tabs_width + 1 < area.right() {
        row.push(vec![Span::styled(file, theme::muted())], None);
    }
    let padding = area.right().saturating_sub(row.x + tabs_width);
    row.push(vec![Span::raw(" ".repeat(usize::from(padding)))], None);
    for (spans, action) in tabs {
        row.push(spans, Some((&mut app.hits, action)));
    }
    frame.render_widget(Paragraph::new(row.line()), area);
}

fn chip<'a>(key: &'a str, label: &'a str, value: String, style: Style) -> Vec<Span<'a>> {
    vec![
        Span::styled(
            key,
            Style::new().fg(theme::ACCENT).add_modifier(Modifier::BOLD),
        ),
        Span::styled(format!(" {label} "), theme::muted()),
        Span::styled(value, style.add_modifier(Modifier::BOLD)),
        Span::raw("   "),
    ]
}

fn draw_chips(frame: &mut Frame, area: Rect, app: &mut App) {
    let tool = app
        .filter
        .tool
        .map_or_else(|| "all".to_owned(), |t| app.tool_name(t).to_owned());
    let period = match app.filter.period {
        Period::All => "all".to_owned(),
        other => other.label(),
    };
    let arrow = if app.descending { "↓" } else { "↑" };
    let sort = match app.sort {
        SortKey::Started => format!("date {arrow}"),
        other => format!("{} {arrow}", other.label()),
    };
    let rolling = match app.rolling_window {
        0 => "off".to_owned(),
        n => format!("{n} runs"),
    };
    let chips = [
        (
            chip(
                "m",
                "metric",
                app.metric.label().to_owned(),
                Style::new().fg(theme::metric(app.metric)),
            ),
            Action::CycleMetric,
        ),
        (chip("f", "tool", tool, Style::new()), Action::CycleTool),
        (
            chip("p", "period", period, Style::new()),
            Action::CyclePeriod,
        ),
        (
            chip(
                "x",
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
        (chip("s", "sort", sort, Style::new()), Action::CycleSort),
        (
            chip("w", "mean", rolling, Style::new().fg(theme::ROLLING)),
            Action::CycleRolling,
        ),
    ];
    let mut row = Row::new(area);
    for (spans, action) in chips {
        if !row.push(spans, Some((&mut app.hits, action))) {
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
    let mut groups: Vec<Vec<Span>> = Vec::new();
    let mut count = vec![Span::styled(
        format!("{} ok", analysis.successful()),
        theme::strong(),
    )];
    if analysis.failures > 0 {
        count.push(Span::styled(
            format!(" · {} failed", analysis.failures),
            Style::new().fg(theme::FAILED),
        ));
    }
    count.push(Span::raw("   "));
    groups.push(count);
    if let Some(summary) = analysis.summary(app.metric) {
        groups.push(kpi("p50", format::duration(summary.p50), Style::new()));
        groups.push(kpi("p90", format::duration(summary.p90), Style::new()));
        if let Some(last) = analysis.values.iter().rev().flatten().next() {
            let ratio = last / summary.p50 - 1.0;
            let mut spans = kpi("last", format::duration(*last), Style::new());
            spans.insert(
                2,
                Span::styled(format!(" {}", format::change(ratio)), theme::change(ratio)),
            );
            groups.push(spans);
        }
        if let Some(trend) = analysis.trend {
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
        groups.push(kpi("mean", format::duration(summary.mean), Style::new()));
        if analysis.outlier_count > 0 {
            groups.push(kpi(
                "outliers",
                analysis.outlier_count.to_string(),
                Style::new().fg(theme::SLOWER),
            ));
        }
        let recent: Vec<f64> = analysis.values.iter().flatten().copied().collect();
        let tail = &recent[recent.len().saturating_sub(24)..];
        if tail.len() > 2 {
            groups.push(vec![Span::styled(
                format::sparkline(tail),
                Style::new().fg(theme::metric(app.metric)),
            )]);
        }
    }
    let mut row = Row::new(area);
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
    let lines = vec![
        Line::from(""),
        Line::styled("No rebuilds match this view", theme::strong()),
        Line::styled(
            format!("{tool} · {}", app.filter.period.label()),
            theme::muted(),
        ),
        Line::from(""),
        Line::from(vec![
            Span::styled("f", Style::new().fg(theme::ACCENT)),
            Span::styled(" tool   ", theme::muted()),
            Span::styled("p", Style::new().fg(theme::ACCENT)),
            Span::styled(" period   ", theme::muted()),
            Span::styled("x", Style::new().fg(theme::ACCENT)),
            Span::styled(" failed", theme::muted()),
        ]),
    ];
    let y = area.y + area.height.saturating_sub(lines.len() as u16) / 2;
    frame.render_widget(
        Paragraph::new(lines).alignment(Alignment::Center),
        Rect::new(area.x, y, area.width, area.bottom() - y),
    );
}

fn draw_footer(frame: &mut Frame, area: Rect, app: &App) {
    let line = if let Some(status) = &app.status {
        let style = match status.level {
            Level::Info => Style::new().fg(theme::ACCENT),
            Level::Error => Style::new().fg(theme::FAILED),
        };
        Line::styled(status.text.clone(), style)
    } else {
        let hints: &[(&str, &str)] = match app.tab {
            Tab::Timeline => &[
                ("j/k", "select"),
                ("h/l", "by time"),
                ("+/-", "zoom"),
                ("drag", "zoom"),
                ("⏎", "log"),
                ("b", "baseline"),
                ("o", "outlier"),
                ("t", "time axis"),
                ("y", "log scale"),
                ("?", "help"),
                ("q", "quit"),
            ],
            Tab::Statistics => &[
                ("m", "metric"),
                ("f", "tool"),
                ("p", "period"),
                ("j/k", "select"),
                ("tab", "timeline"),
                ("?", "help"),
                ("q", "quit"),
            ],
        };
        let mut row = Row::new(area);
        for (key, label) in hints {
            let spans = vec![
                Span::styled(*key, Style::new().fg(theme::ACCENT)),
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

/// A block title with one space of padding on each side.
fn title<'a>(spans: impl IntoIterator<Item = Span<'a>>) -> Line<'a> {
    let mut all = vec![Span::raw(" ")];
    all.extend(spans);
    all.push(Span::raw(" "));
    Line::from(all)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::{SAMPLE, sample_app};
    use crossterm::event::{Event, KeyCode};
    use ratatui::{Terminal, backend::TestBackend};

    pub fn screen(app: &mut App, width: u16, height: u16) -> String {
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        terminal.draw(|f| draw(f, app)).unwrap();
        let buffer = terminal.backend().buffer();
        (0..buffer.area.height)
            .map(|y| {
                (0..buffer.area.width)
                    .map(|x| buffer[(x, y)].symbol())
                    .collect::<String>()
                    + "\n"
            })
            .collect()
    }

    fn press(app: &mut App, code: KeyCode) {
        app.handle(Event::Key(code.into()));
    }

    #[test]
    fn renders_every_view_at_many_sizes() {
        let mut app = sample_app("ui-sizes", SAMPLE);
        for (w, h) in [(44, 14), (60, 20), (100, 30), (120, 40), (200, 60)] {
            for tab in Tab::ALL {
                app.tab = tab;
                let text = screen(&mut app, w, h);
                assert!(text.contains("NixOS build times"), "{w}×{h}\n{text}");
            }
            app.tab = Tab::Timeline;
            assert!(screen(&mut app, w, h).contains("1m 30s"), "{w}×{h}");
        }
        assert!(screen(&mut app, 30, 10).contains("too small"));
    }

    #[test]
    fn shows_details_tooltips_and_overlays() {
        let mut app = sample_app("ui-details", SAMPLE);
        let text = screen(&mut app, 140, 40);
        assert!(text.contains("nh"));
        assert!(text.contains("10m 22s"));
        assert!(text.contains("vs p50"));
        let plot = app.hits.plot.expect("plot geometry");
        app.hover = Some(ratatui::layout::Position::new(plot.area.x, plot.area.y + 1));
        let text = screen(&mut app, 140, 40);
        assert!(
            text.contains("Mon 02 Nov") || text.contains("Sun 02 Nov"),
            "{text}"
        );
        press(&mut app, KeyCode::Char('?'));
        assert!(screen(&mut app, 120, 40).contains("Keyboard"));
        press(&mut app, KeyCode::Esc);
        press(&mut app, KeyCode::Char('2'));
        let text = screen(&mut app, 140, 40);
        assert!(text.contains("Percentiles"));
        assert!(text.contains("By tool"));
        assert!(text.contains("pinned"));
    }

    #[test]
    fn selected_row_keeps_its_bar_visible() {
        let mut app = sample_app("ui-bar", SAMPLE);
        let mut terminal = Terminal::new(TestBackend::new(120, 40)).unwrap();
        terminal.draw(|f| draw(f, &mut app)).unwrap();
        let buffer = terminal.backend().buffer();
        let table = app.hits.table;
        let row = table.y + (app.cursor - app.table_offset) as u16;
        let bar: Vec<_> = (0..buffer.area.width)
            .map(|x| &buffer[(x, row)])
            .filter(|cell| cell.symbol() == "█")
            .collect();
        assert!(!bar.is_empty());
        assert!(
            bar.iter()
                .all(|cell| cell.fg == theme::ACCENT && !cell.modifier.contains(Modifier::REVERSED))
        );
    }

    #[test]
    fn empty_filters_and_errors_keep_rendering() {
        let mut app = sample_app("ui-empty", SAMPLE);
        app.filter.period = Period::Last(3600);
        app.now = crate::fixtures::at("2030-01-01T00:00:00Z");
        app.apply(Action::ToggleFailed);
        let text = screen(&mut app, 100, 30);
        assert!(text.contains("No rebuilds match"), "{text}");
        std::fs::write(&app.path, "2026-11-02T17:00:00Z,build,5,1\n").unwrap();
        app.apply(Action::Reload);
        assert!(screen(&mut app, 120, 40).contains("No successful timed builds yet"));
    }

    #[test]
    fn many_rebuilds_render_and_scroll() {
        let mut text = String::new();
        for i in 0..5000i64 {
            let started = 1_760_000_000 + i * 3600;
            let time = chrono::DateTime::from_timestamp(started, 0).unwrap();
            let seconds = 30 + (i * 7919) % 900;
            let exit = i32::from(i % 17 == 0);
            text += &format!(
                "{},build,{seconds},{exit}\n",
                time.format("%Y-%m-%dT%H:%M:%SZ")
            );
            text += &format!(
                "{},activate,{},0\n",
                time.format("%Y-%m-%dT%H:%M:%SZ"),
                seconds % 40
            );
        }
        let mut app = sample_app("ui-many", &text);
        app.apply(Action::ToggleFailed);
        for action in [
            Action::First,
            Action::PageDown,
            Action::ZoomIn,
            Action::ToggleTimeAxis,
            Action::ToggleLogScale,
        ] {
            app.apply(action);
            let screen = screen(&mut app, 160, 50);
            assert!(screen.contains("NixOS build times"));
        }
        assert!(app.table_offset > 0 || app.cursor < app.hits.table_rows);
        let selected = app.selected().unwrap().clone();
        assert!(
            app.visible_positions()
                .contains(&app.selected_position().unwrap())
        );
        assert_eq!(app.selected().unwrap(), &selected);
    }
}

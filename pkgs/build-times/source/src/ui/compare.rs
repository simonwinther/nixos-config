//! Two groups of rebuilds side by side: box plots on a shared axis per
//! metric, a table of figures and a verdict in words.

use super::{
    theme,
    widgets::{Strip, boxplot, panel, right, strip_axis, title},
};
use crate::{
    analysis::Metric,
    app::App,
    compare::{Comparison, Side},
    format,
};
use ratatui::{
    Frame,
    layout::{Alignment, Constraint, Layout, Rect},
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{Cell, Paragraph, Row, Table, Wrap},
};

pub fn draw(frame: &mut Frame, area: Rect, app: &App) {
    let mut block = panel(format!("Compare · {}", app.versus.label())).title(
        title([
            Span::styled("v", theme::key()),
            Span::styled(" next comparison  ", theme::muted()),
            Span::styled("b", theme::key()),
            Span::styled(" pin baseline  ", theme::muted()),
            Span::styled("m", theme::key()),
            Span::styled(" metric", theme::muted()),
        ])
        .alignment(Alignment::Right),
    );
    let comparison = match app.comparison() {
        Ok(comparison) => comparison,
        Err(reason) => {
            block = block.title_bottom(title([Span::styled("nothing to compare", theme::muted())]));
            let inner = block.inner(area);
            frame.render_widget(block, area);
            let y = inner.y + inner.height.saturating_sub(3) / 2;
            frame.render_widget(
                Paragraph::new(vec![
                    Line::styled("No comparison in this view", theme::strong()),
                    Line::styled(reason.clone(), theme::muted()),
                ])
                .alignment(Alignment::Center)
                .wrap(Wrap { trim: true }),
                Rect::new(inner.x, y, inner.width, inner.bottom().saturating_sub(y)),
            );
            return;
        }
    };
    let inner = block.inner(area);
    frame.render_widget(block, area);
    let [header, plots, table, verdicts] = Layout::vertical([
        Constraint::Length(4),
        Constraint::Length(10),
        Constraint::Length(5),
        Constraint::Fill(1),
    ])
    .areas(inner);
    draw_header(frame, header, comparison);
    draw_plots(frame, plots, app, comparison);
    draw_table(frame, table, app, comparison);
    let lines: Vec<Line> = Metric::ALL
        .iter()
        .map(|metric| {
            let style = if *metric == app.metric {
                theme::strong()
            } else {
                theme::muted()
            };
            let contrast = comparison.contrast(*metric);
            let marker = if contrast.significant() {
                "● "
            } else {
                "○ "
            };
            Line::from(vec![
                Span::styled(marker, Style::new().fg(theme::metric(*metric))),
                Span::styled(comparison.verdict(*metric), style),
            ])
        })
        .collect();
    frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: true }), verdicts);
}

fn side_line(name: &str, side: &Side, color: ratatui::style::Color) -> Line<'static> {
    Line::from(vec![
        Span::styled(
            format!("{name} ■ "),
            Style::new().fg(color).add_modifier(Modifier::BOLD),
        ),
        Span::styled(format!("{:<24}", side.label), theme::strong()),
        Span::styled(
            format!(
                "{} · {}",
                format::count(side.positions.len(), "run"),
                side.span()
            ),
            theme::muted(),
        ),
    ])
}

fn draw_header(frame: &mut Frame, area: Rect, comparison: &Comparison) {
    let lines = vec![
        Line::styled(capitalize(&comparison.basis), theme::muted()),
        Line::from(""),
        side_line("A", &comparison.a, theme::SIDE_A),
        side_line("B", &comparison.b, theme::SIDE_B),
    ];
    frame.render_widget(Paragraph::new(lines), area);
}

fn capitalize(text: &str) -> String {
    let mut chars = text.chars();
    chars
        .next()
        .map(|c| c.to_uppercase().chain(chars).collect())
        .unwrap_or_default()
}

fn draw_plots(frame: &mut Frame, area: Rect, app: &App, comparison: &Comparison) {
    let label = 13u16;
    if area.width <= label + 10 || area.height < 3 {
        return;
    }
    let buffer = frame.buffer_mut();
    let mut y = area.y;
    for metric in Metric::ALL {
        if y + 3 > area.bottom() {
            break;
        }
        let (a, b) = (comparison.a.summary(metric), comparison.b.summary(metric));
        let style = Style::new().fg(theme::metric(metric));
        let name_style = if metric == app.metric {
            style.add_modifier(Modifier::BOLD | Modifier::UNDERLINED)
        } else {
            style
        };
        buffer.set_string(area.x, y, metric.label(), name_style);
        let (Some(a), Some(b)) = (a, b) else {
            buffer.set_string(area.x + label, y, "too few values", theme::muted());
            y += 3;
            continue;
        };
        let strip = Strip::new(
            a.p05.min(b.p05),
            a.p95.max(b.p95),
            area.x + label + 2,
            area.width - label - 3,
        );
        for (offset, (name, summary, color)) in [("A", a, theme::SIDE_A), ("B", b, theme::SIDE_B)]
            .into_iter()
            .enumerate()
        {
            let row = y + offset as u16;
            buffer.set_string(area.x + label, row, name, Style::new().fg(color));
            boxplot(buffer, row, &strip, summary, color);
        }
        strip_axis(buffer, y + 2, &strip);
        if strip.log {
            buffer.set_string(area.x + 2, y + 2, "log", theme::muted());
        }
        y += 3;
    }
    if y < area.bottom() {
        buffer.set_string(
            area.x + label + 2,
            y,
            "box: middle half · ┃ median · whiskers: 5th–95th percentile",
            theme::muted(),
        );
    }
}

fn draw_table(frame: &mut Frame, area: Rect, app: &App, comparison: &Comparison) {
    let header = Row::new(
        [
            "",
            "n A",
            "n B",
            "p50 A",
            "p50 B",
            "median Δ",
            "typical Δ",
            "P(B>A)",
            "test",
        ]
        .into_iter()
        .enumerate()
        .map(|(i, h)| {
            if i == 0 { Cell::from(h) } else { right(h) }
                .style(theme::muted().add_modifier(Modifier::BOLD))
        }),
    );
    let rows = Metric::ALL.map(|metric| {
        let contrast = comparison.contrast(metric);
        let (a, b) = (comparison.a.summary(metric), comparison.b.summary(metric));
        let style = Style::new().fg(theme::metric(metric));
        let label = Cell::from(metric.label()).style(if metric == app.metric {
            style.add_modifier(Modifier::BOLD)
        } else {
            style
        });
        let count = |s: Option<&crate::stats::Summary>| right(s.map_or(0, |s| s.count).to_string());
        let median = |s: Option<&crate::stats::Summary>| {
            right(s.map_or("—".into(), |s| format::duration(s.p50)))
        };
        let change = |ratio: Option<f64>| match ratio {
            Some(r) => right(format::change(r)).style(theme::change(r)),
            None => right("—"),
        };
        let test = contrast.test.map_or_else(
            || right("—"),
            |t| {
                right(format::p_value(t.p)).style(if t.p < 0.05 {
                    theme::strong()
                } else {
                    theme::muted()
                })
            },
        );
        Row::new([
            label,
            count(a),
            count(b),
            median(a),
            median(b),
            change(contrast.median_change),
            change(contrast.shift),
            right(
                contrast
                    .test
                    .map_or("—".into(), |t| format!("{:.2}", t.superiority)),
            ),
            test,
        ])
    });
    let widths = [
        Constraint::Length(11),
        Constraint::Length(5),
        Constraint::Length(5),
        Constraint::Length(8),
        Constraint::Length(8),
        Constraint::Length(9),
        Constraint::Length(10),
        Constraint::Length(7),
        Constraint::Length(10),
    ];
    frame.render_widget(
        Table::new(rows, widths).header(header).column_spacing(1),
        area,
    );
}

//! Help and log viewer, drawn over the current view.

use super::{theme, title};
use crate::app::{App, LogView, Overlay};
use ratatui::{
    Frame,
    layout::{Alignment, Constraint, Flex, Layout, Rect},
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{Block, BorderType, Clear, Padding, Paragraph},
};

const KEYS: &[(&str, &[(&str, &str)])] = &[
    (
        "Navigate",
        &[
            ("j k ↓ ↑", "next / previous row"),
            ("h l ← →", "earlier / later rebuild"),
            ("J K PgDn PgUp", "page"),
            ("g G Home End", "first / last row"),
            ("o O", "next / previous outlier"),
            ("Tab 1 2", "timeline / statistics"),
        ],
    ),
    (
        "Chart",
        &[
            ("+ - wheel", "zoom around selection / mouse"),
            ("drag", "zoom to a range"),
            ("[ ]", "pan"),
            ("0 Esc", "reset zoom"),
            ("t", "rebuild order / time axis"),
            ("y", "linear / log scale"),
            ("a", "activation line"),
            ("w", "rolling mean window"),
        ],
    ),
    (
        "Data",
        &[
            ("m", "metric: build, activation, total"),
            ("f", "tool: all, pinned, nh"),
            ("p", "period: all, 7d, 30d, 90d, 365d"),
            ("x", "show failed rebuilds"),
            ("s S", "sort column / direction"),
            ("b", "pin selection as baseline"),
            ("⏎ double-click", "view the rebuild's log"),
            ("r", "reload (also automatic)"),
            ("q Ctrl-C", "quit"),
        ],
    ),
];

pub fn draw(frame: &mut Frame, app: &mut App) {
    match &mut app.overlay {
        None => {}
        Some(Overlay::Help) => draw_help(frame),
        Some(Overlay::Log(log)) => draw_log(frame, log),
    }
}

fn centered(area: Rect, width: u16, height: u16) -> Rect {
    let [area] = Layout::horizontal([Constraint::Length(width.min(area.width))])
        .flex(Flex::Center)
        .areas(area);
    let [area] = Layout::vertical([Constraint::Length(height.min(area.height))])
        .flex(Flex::Center)
        .areas(area);
    area
}

fn draw_help(frame: &mut Frame) {
    let mut lines = Vec::new();
    for (group, keys) in KEYS {
        if !lines.is_empty() {
            lines.push(Line::from(""));
        }
        lines.push(Line::styled(*group, theme::strong()));
        for (key, description) in *keys {
            lines.push(Line::from(vec![
                Span::styled(format!("  {key:<16}"), Style::new().fg(theme::ACCENT)),
                Span::raw(*description),
            ]));
        }
    }
    lines.push(Line::from(""));
    lines.push(Line::styled(
        "Outliers: modified z-score above 3.5 on log durations. Trend: Theil–Sen slope.",
        theme::muted(),
    ));
    let area = centered(frame.area(), 84, lines.len() as u16 + 2);
    frame.render_widget(Clear, area);
    frame.render_widget(
        Paragraph::new(lines).block(
            Block::bordered()
                .border_type(BorderType::Rounded)
                .border_style(Style::new().fg(theme::ACCENT))
                .title(title([Span::styled("Keyboard and mouse", theme::title())]))
                .title_bottom(
                    title([Span::styled("any key closes", theme::muted())])
                        .alignment(Alignment::Right),
                )
                .padding(Padding::horizontal(1)),
        ),
        area,
    );
}

fn draw_log(frame: &mut Frame, log: &mut LogView) {
    let screen = frame.area();
    let area = centered(
        screen,
        screen.width.saturating_sub(4),
        screen.height.saturating_sub(2),
    );
    let height = usize::from(area.height.saturating_sub(2));
    log.height = height.max(1);
    let top = log.top();
    let bottom = (top + height).min(log.lines.len());
    let lines: Vec<Line> = log.lines[top..bottom]
        .iter()
        .map(|line| {
            let lower = line.to_ascii_lowercase();
            let style = if lower.contains("error") || lower.contains("failed") {
                Style::new().fg(theme::FAILED)
            } else if lower.contains("warning") {
                Style::new().fg(theme::ACCENT)
            } else if lower.starts_with("nixos ") || lower.starts_with("built system") {
                theme::strong()
            } else {
                Style::new()
            };
            Line::styled(line.as_str(), style)
        })
        .collect();
    let name = log
        .path
        .file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    let position = if log.lines.is_empty() {
        "empty".to_owned()
    } else {
        format!("{}–{} of {}", top + 1, bottom, log.lines.len())
    };
    let mut footer = vec![Span::styled(position, theme::muted())];
    if log.truncated {
        footer.insert(
            0,
            Span::styled("tail only · ", Style::new().fg(theme::ACCENT)),
        );
    }
    frame.render_widget(Clear, area);
    frame.render_widget(
        Paragraph::new(lines).block(
            Block::bordered()
                .border_type(BorderType::Rounded)
                .border_style(Style::new().fg(theme::ACCENT))
                .title(title([
                    Span::styled("Log ", theme::title()),
                    Span::styled(name, theme::muted().add_modifier(Modifier::ITALIC)),
                ]))
                .title(
                    title([Span::styled(
                        "j/k scroll · g/G ends · q close",
                        theme::muted(),
                    )])
                    .alignment(Alignment::Right),
                )
                .title_bottom(title(footer).alignment(Alignment::Right)),
        ),
        area,
    );
}

//! The rebuild table. Only the rows on screen are built, so its cost does not
//! grow with the history. Column headings sort when clicked.

use super::{theme, widgets::title};
use crate::{
    analysis::Metric,
    app::{App, Hits, SortKey},
    format,
    history::{Kind, Outcome},
    stats::Direction,
};
use ratatui::{
    Frame,
    layout::{Alignment, Constraint, Rect},
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Cell, Row, Scrollbar, ScrollbarOrientation, ScrollbarState, Table},
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Column {
    Number,
    Started,
    Tool,
    Build,
    Activation,
    Total,
    Bar,
    Change,
    Derivations,
    Flags,
}

impl Column {
    fn width(self) -> u16 {
        match self {
            Self::Number => 5,
            Self::Started => 16,
            Self::Tool => 7,
            Self::Build | Self::Total => 8,
            Self::Activation => 10,
            Self::Bar => 0,
            Self::Change => 7,
            Self::Derivations => 5,
            Self::Flags => 2,
        }
    }

    fn heading(self) -> &'static str {
        match self {
            Self::Number => "#",
            Self::Started => "started",
            Self::Tool => "tool",
            Self::Build => "build",
            Self::Activation => "activation",
            Self::Total => "total",
            Self::Bar => "",
            Self::Change => "vs p50",
            Self::Derivations => "drv",
            Self::Flags => "",
        }
    }

    fn sort_key(self) -> Option<SortKey> {
        match self {
            Self::Started | Self::Number => Some(SortKey::Started),
            Self::Tool => Some(SortKey::Tool),
            Self::Build => Some(SortKey::Build),
            Self::Activation => Some(SortKey::Activation),
            Self::Total => Some(SortKey::Total),
            _ => None,
        }
    }

    fn right_aligned(self) -> bool {
        matches!(
            self,
            Self::Number
                | Self::Build
                | Self::Activation
                | Self::Total
                | Self::Change
                | Self::Derivations
        )
    }
}

/// Columns that fit, dropping the least useful first; the bar takes the rest.
fn columns(width: u16, derivations: bool) -> Vec<Column> {
    use Column::*;
    let mut columns = vec![
        Number,
        Started,
        Tool,
        Build,
        Activation,
        Total,
        Bar,
        Change,
        Derivations,
        Flags,
    ];
    if !derivations {
        columns.retain(|c| *c != Derivations);
    }
    for drop in [Derivations, Total, Change, Tool, Number] {
        let fixed: u16 = columns.iter().map(|c| c.width() + 1).sum();
        if fixed + 10 <= width {
            break;
        }
        columns.retain(|c| *c != drop);
    }
    columns
}

fn aligned(column: Column, line: Line) -> Line {
    if column.right_aligned() {
        line.alignment(Alignment::Right)
    } else {
        line
    }
}

pub fn draw(frame: &mut Frame, area: Rect, app: &App, hits: &mut Hits) {
    let rows = app.order.len();
    let body = Rect::new(
        area.x,
        area.y + 2,
        area.width.saturating_sub(1),
        area.height.saturating_sub(2),
    );
    let height = usize::from(body.height);
    // Keep the cursor on screen with the least scrolling.
    let mut offset = app.table_offset;
    if app.cursor < offset {
        offset = app.cursor;
    } else if height > 0 && app.cursor >= offset + height {
        offset = app.cursor + 1 - height;
    }
    offset = offset.min(rows.saturating_sub(height));
    hits.table = body;
    hits.table_rows = height;
    hits.table_offset = offset;

    let derivations = !app.logs.facts.is_empty();
    let columns = columns(body.width, derivations);
    let fixed: u16 = columns.iter().map(|c| c.width() + 1).sum();
    let bar_width = body.width.saturating_sub(fixed).max(1);
    let metric = app.metric;
    let view = app.view();
    let summary = app.analysis.summary(metric);
    let longest = summary.map_or(0.0, |s| s.max).max(1.0);
    let median = summary.map(|s| s.p50);
    let pinned = app.pinned_position();
    let shown = offset..(offset + height).min(rows);

    let table_rows: Vec<Row> = shown
        .clone()
        .map(|index| {
            let position = app.order[index] as usize;
            let context = RowContext {
                app,
                position,
                selected: index == app.cursor,
                pinned: pinned == Some(position),
                metric,
                value: view.values[position],
                outlier: view.outliers[position].map(|o| o.direction),
                median,
                longest,
                bar_width,
            };
            Row::new(columns.iter().map(|column| {
                let (text, style) = context.cell(*column);
                Cell::from(aligned(*column, Line::from(text))).style(style)
            }))
        })
        .collect();

    let mut x = body.x;
    let header = Row::new(columns.iter().map(|column| {
        let width = if *column == Column::Bar {
            bar_width
        } else {
            column.width()
        };
        if let Some(key) = column.sort_key() {
            hits.headers.push((Rect::new(x, area.y + 1, width, 1), key));
        }
        x += width + 1;
        let active = column.sort_key() == Some(app.sort) && *column != Column::Number;
        let mut text = column.heading().to_owned();
        if active {
            text.push_str(if app.descending { " ↓" } else { " ↑" });
        }
        let style = if active {
            Style::new().fg(theme::ACCENT).add_modifier(Modifier::BOLD)
        } else {
            theme::muted().add_modifier(Modifier::BOLD)
        };
        Cell::from(aligned(*column, Line::from(text))).style(style)
    }));
    let widths: Vec<Constraint> = columns
        .iter()
        .map(|c| match c {
            Column::Bar => Constraint::Length(bar_width),
            other => Constraint::Length(other.width()),
        })
        .collect();
    let range = if rows == 0 {
        "empty".to_owned()
    } else {
        format!("{}–{} of {rows}", shown.start + 1, shown.end)
    };
    let mut heading = vec![
        Span::styled("Rebuilds", theme::title()),
        Span::styled(
            format!(" · {}", metric.label()),
            Style::new().fg(theme::metric(metric)),
        ),
    ];
    if !app.filter.query.is_empty() {
        heading.push(Span::styled(
            format!(" · /{}", app.filter.query.text()),
            Style::new().fg(theme::ACCENT),
        ));
    }
    let block = Block::new()
        .borders(Borders::TOP)
        .border_style(theme::border())
        .title(title(heading))
        .title(title([Span::styled(range, theme::muted())]).alignment(Alignment::Right));
    let table = Table::new(table_rows, widths)
        .header(header)
        .column_spacing(1)
        .block(block);
    frame.render_widget(
        table,
        Rect::new(area.x, area.y, area.width.saturating_sub(1), area.height),
    );
    if rows > height && height > 0 {
        let mut state = ScrollbarState::new(rows.saturating_sub(height)).position(offset);
        frame.render_stateful_widget(
            Scrollbar::new(ScrollbarOrientation::VerticalRight)
                .begin_symbol(None)
                .end_symbol(None)
                .track_symbol(Some("│"))
                .track_style(theme::muted())
                .thumb_style(Style::new().fg(theme::ACCENT)),
            Rect::new(area.right() - 1, body.y, 1, body.height),
            &mut state,
        );
    }
}

struct RowContext<'a> {
    app: &'a App,
    position: usize,
    selected: bool,
    pinned: bool,
    metric: Metric,
    value: Option<f64>,
    outlier: Option<Direction>,
    median: Option<f64>,
    longest: f64,
    bar_width: u16,
}

impl RowContext<'_> {
    fn cell(&self, column: Column) -> (String, Style) {
        let app = self.app;
        let rebuild = app.rebuild_at(self.position);
        let emphasis = if self.selected {
            theme::strong()
        } else {
            Style::new()
        };
        match column {
            Column::Number => {
                let marker = if self.selected { "▶" } else { "" };
                let style = if self.selected {
                    Style::new().fg(theme::ACCENT).add_modifier(Modifier::BOLD)
                } else {
                    theme::muted()
                };
                (format!("{marker}{}", self.position + 1), style)
            }
            Column::Started => {
                let style = if self.selected {
                    Style::new()
                        .fg(theme::ACCENT)
                        .add_modifier(Modifier::REVERSED | Modifier::BOLD)
                } else {
                    Style::new()
                };
                (format::time(rebuild.started, "%a %d %b %H:%M"), style)
            }
            Column::Tool => (
                app.tool_name(rebuild.tool).to_owned(),
                theme::muted().patch(emphasis),
            ),
            Column::Build if !rebuild.succeeded() => {
                let symbol = match rebuild.outcome() {
                    Outcome::Interrupted => "⊘",
                    Outcome::Killed => "☠",
                    _ => "✗",
                };
                (
                    format!("{symbol} {}", format::duration(f64::from(rebuild.seconds))),
                    Style::new().fg(theme::FAILED),
                )
            }
            Column::Build if rebuild.kind == Kind::Update => ("update".to_owned(), theme::muted()),
            Column::Build | Column::Activation | Column::Total => {
                let metric = match column {
                    Column::Build => Metric::Build,
                    Column::Activation => Metric::Activation,
                    _ => Metric::Total,
                };
                let style = if metric == self.metric {
                    emphasis.fg(theme::metric(metric))
                } else {
                    emphasis
                };
                (format::optional_duration(metric.value(rebuild)), style)
            }
            Column::Bar => {
                let bar = self.value.map_or_else(String::new, |v| {
                    format::bar(v, self.longest, usize::from(self.bar_width))
                });
                // Reversing the bar would hide it, so the selection recolours it.
                let color = if self.selected {
                    theme::ACCENT
                } else {
                    theme::metric(self.metric)
                };
                (bar, Style::new().fg(color))
            }
            Column::Change => match (self.value, self.median) {
                (Some(value), Some(median)) if median > 0.0 => {
                    let ratio = value / median - 1.0;
                    (format::change(ratio), theme::change(ratio))
                }
                _ => (String::new(), Style::new()),
            },
            Column::Derivations => {
                let count = app
                    .logs
                    .facts
                    .get(rebuild.started)
                    .and_then(|f| f.derivations)
                    .map_or_else(String::new, |n| n.to_string());
                (count, theme::muted())
            }
            Column::Flags => {
                let (symbol, style) = if !rebuild.succeeded() {
                    ("✗", Style::new().fg(theme::FAILED))
                } else if self.pinned {
                    ("◆", theme::strong())
                } else if let Some(direction) = self.outlier {
                    match direction {
                        Direction::Slow => ("▲", Style::new().fg(theme::SLOWER)),
                        Direction::Fast => ("▼", Style::new().fg(theme::ACTIVATION)),
                    }
                } else if app.logs.facts.lock_changed(rebuild.started) {
                    ("▿", Style::new().fg(theme::LOCK))
                } else {
                    ("", Style::new())
                };
                (symbol.to_owned(), style)
            }
        }
    }
}

//! The rebuild table. Only the rows on screen are built, so its cost does not
//! grow with the history.

use super::{theme, title};
use crate::{
    analysis::Metric,
    app::{App, SortKey},
    format,
    history::Kind,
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
    Flag,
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
            Self::Change => 9,
            Self::Flag => 1,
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
            Self::Flag => "",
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
            Self::Number | Self::Build | Self::Activation | Self::Total | Self::Change
        )
    }
}

/// Columns that fit, dropping the least useful first; the bar takes the rest.
fn columns(width: u16) -> Vec<Column> {
    use Column::*;
    let mut columns = vec![
        Number, Started, Tool, Build, Activation, Total, Bar, Change, Flag,
    ];
    for drop in [Total, Change, Tool, Number] {
        let fixed: u16 = columns.iter().map(|c| c.width() + 1).sum();
        if fixed + 10 <= width {
            break;
        }
        columns.retain(|c| *c != drop);
    }
    columns
}

pub fn draw(frame: &mut Frame, area: Rect, app: &mut App) {
    let rows = app.order.len();
    let body = Rect::new(
        area.x,
        area.y + 2,
        area.width.saturating_sub(1),
        area.height.saturating_sub(2),
    );
    let height = usize::from(body.height);
    // Keep the cursor on screen with the least scrolling.
    if app.cursor < app.table_offset {
        app.table_offset = app.cursor;
    } else if height > 0 && app.cursor >= app.table_offset + height {
        app.table_offset = app.cursor + 1 - height;
    }
    app.table_offset = app.table_offset.min(rows.saturating_sub(height));
    app.hits.table = body;
    app.hits.table_rows = height;

    let columns = columns(body.width);
    let fixed: u16 = columns.iter().map(|c| c.width() + 1).sum();
    let bar_width = body.width.saturating_sub(fixed).max(1);
    let metric = app.metric;
    let longest = app.analysis.summary(metric).map_or(0.0, |s| s.max).max(1.0);
    let median = app.analysis.summary(metric).map(|s| s.p50);
    let selected = app.cursor;
    let pinned = app.pinned;
    let shown = app.table_offset..(app.table_offset + height).min(rows);

    let table_rows: Vec<Row> = shown
        .clone()
        .map(|index| {
            let position = app.order[index] as usize;
            let context = RowContext {
                app,
                position,
                selected: index == selected,
                pinned: pinned == Some(app.analysis.rows[position]),
                metric,
                median,
                longest,
                bar_width,
            };
            Row::new(columns.iter().map(|column| {
                let (text, style) = context.cell(*column);
                let line = Line::from(text);
                Cell::from(if column.right_aligned() {
                    line.alignment(Alignment::Right)
                } else {
                    line
                })
                .style(style)
            }))
        })
        .collect();

    let header = Row::new(columns.iter().map(|column| {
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
        let line = Line::from(text);
        Cell::from(if column.right_aligned() {
            line.alignment(Alignment::Right)
        } else {
            line
        })
        .style(style)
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
    let block = Block::new()
        .borders(Borders::TOP)
        .border_style(theme::border())
        .title(title([
            Span::styled("Rebuilds", theme::title()),
            Span::styled(
                format!(" · {}", metric.label()),
                Style::new().fg(theme::metric(metric)),
            ),
        ]))
        .title(title([Span::styled(range, theme::muted())]).alignment(Alignment::Right));
    let table = Table::new(table_rows, widths)
        .header(header)
        .column_spacing(1)
        .block(block);
    frame.render_widget(
        table,
        Rect::new(area.x, area.y, area.width - 1, area.height),
    );
    if rows > height && height > 0 {
        let mut state = ScrollbarState::new(rows.saturating_sub(height)).position(app.table_offset);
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
    median: Option<f64>,
    longest: f64,
    bar_width: u16,
}

impl RowContext<'_> {
    fn cell(&self, column: Column) -> (String, Style) {
        let app = self.app;
        let rebuild = app.rebuild_at(self.position);
        let value = app.analysis.values[self.position];
        let emphasis = if self.selected {
            theme::strong()
        } else {
            Style::new()
        };
        match column {
            Column::Number => (format!("{}", self.position + 1), theme::muted()),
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
            Column::Tool => (app.tool_name(rebuild.tool).to_owned(), theme::muted()),
            Column::Build if !rebuild.succeeded() => (
                format!("✗ {}", format::duration(f64::from(rebuild.seconds))),
                Style::new().fg(theme::FAILED),
            ),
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
                let bar = value.map_or_else(String::new, |v| {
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
            Column::Change => match (value, self.median) {
                (Some(value), Some(median)) if median > 0.0 => {
                    let ratio = value / median - 1.0;
                    (format::change(ratio), theme::change(ratio))
                }
                _ => (String::new(), Style::new()),
            },
            Column::Flag => {
                let (symbol, style) = if !rebuild.succeeded() {
                    ("✗", Style::new().fg(theme::FAILED))
                } else if self.pinned {
                    ("◆", theme::strong())
                } else {
                    match app.analysis.outliers[self.position].map(|o| o.direction) {
                        Some(Direction::Slow) => ("▲", Style::new().fg(theme::SLOWER)),
                        Some(Direction::Fast) => ("▼", Style::new().fg(theme::ACTIVATION)),
                        None => ("", Style::new()),
                    }
                };
                (symbol.to_owned(), style)
            }
        }
    }
}

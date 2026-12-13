//! Small drawing helpers shared by the views.

use super::theme;
use crate::{app::Action, format, stats::Summary};
use ratatui::{
    buffer::Buffer,
    layout::{Alignment, Rect},
    style::{Color, Style},
    text::{Line, Span},
    widgets::{Block, BorderType, Cell, Padding},
};

/// Lays out spans left to right, recording clickable ones.
pub struct SpanRow<'a> {
    pub spans: Vec<Span<'a>>,
    pub x: u16,
    area: Rect,
}

impl<'a> SpanRow<'a> {
    pub fn new(area: Rect) -> Self {
        Self {
            spans: Vec::new(),
            x: area.x,
            area,
        }
    }

    pub fn width(spans: &[Span]) -> u16 {
        spans.iter().map(|s| s.width() as u16).sum()
    }

    pub fn remaining(&self) -> u16 {
        self.area.right().saturating_sub(self.x)
    }

    /// Adds the spans if they fit; returns whether they did.
    pub fn push(
        &mut self,
        spans: Vec<Span<'a>>,
        button: Option<(&mut Vec<(Rect, Action)>, Action)>,
    ) -> bool {
        let width = Self::width(&spans);
        if width > self.remaining() {
            return false;
        }
        if let Some((buttons, action)) = button {
            buttons.push((Rect::new(self.x, self.area.y, width, 1), action));
        }
        self.x += width;
        self.spans.extend(spans);
        true
    }

    /// Fills up to `right_width` columns before the right edge.
    pub fn pad_to_right(&mut self, right_width: u16) {
        let padding = self.remaining().saturating_sub(right_width);
        if padding > 0 {
            self.spans.push(Span::raw(" ".repeat(usize::from(padding))));
            self.x += padding;
        }
    }

    pub fn line(self) -> Line<'a> {
        Line::from(self.spans)
    }
}

/// A block title with one space of padding on each side.
pub fn title<'a>(spans: impl IntoIterator<Item = Span<'a>>) -> Line<'a> {
    let mut all = vec![Span::raw(" ")];
    all.extend(spans);
    all.push(Span::raw(" "));
    Line::from(all)
}

pub fn panel<'a>(name: impl Into<String>) -> Block<'a> {
    Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(theme::border())
        .title(title([Span::styled(name.into(), theme::title())]))
        .padding(Padding::horizontal(1))
}

pub fn right<'a>(text: impl Into<String>) -> Cell<'a> {
    Cell::from(Line::from(text.into()).alignment(Alignment::Right))
}

/// Sets one cell if it lies inside the buffer.
pub fn put(buffer: &mut Buffer, x: u16, y: u16, symbol: &str, style: Style) {
    if buffer.area.contains((x, y).into()) {
        buffer[(x, y)].set_symbol(symbol).set_style(style);
    }
}

pub fn is_blank(buffer: &Buffer, x: u16, y: u16) -> bool {
    buffer.area.contains((x, y).into()) && buffer[(x, y)].symbol() == " "
}

/// Copies drawn cells of `layer` into `buffer` where `buffer` is still blank,
/// so a line passes behind bars instead of cutting through them.
pub fn underlay(buffer: &mut Buffer, layer: &Buffer) {
    let area = layer.area.intersection(buffer.area);
    for y in area.top()..area.bottom() {
        for x in area.left()..area.right() {
            let cell = &layer[(x, y)];
            let symbol = cell.symbol();
            if symbol != " " && symbol != "\u{2800}" && buffer[(x, y)].symbol() == " " {
                buffer[(x, y)] = cell.clone();
            }
        }
    }
}

const EIGHTHS_UP: [&str; 9] = [" ", "▁", "▂", "▃", "▄", "▅", "▆", "▇", "█"];

/// The block character filling `eighths` (0..=8) of a cell from the bottom.
pub fn lower_block(eighths: usize) -> &'static str {
    EIGHTHS_UP[eighths.min(8)]
}

/// Maps durations onto the columns of a horizontal strip, on a log scale
/// when they span more than an order of magnitude.
#[derive(Clone, Copy, Debug)]
pub struct Strip {
    pub low: f64,
    pub high: f64,
    pub log: bool,
    pub x: u16,
    pub width: u16,
}

/// Readable tick values for duration axes.
const TICKS: [f64; 19] = [
    1.0, 2.0, 5.0, 10.0, 20.0, 30.0, 60.0, 120.0, 300.0, 600.0, 900.0, 1200.0, 1800.0, 3600.0,
    7200.0, 10_800.0, 21_600.0, 43_200.0, 86_400.0,
];

impl Strip {
    pub fn new(low: f64, high: f64, x: u16, width: u16) -> Self {
        let low = low.max(0.0);
        let high = high.max(low + 1.0);
        let log = high / low.max(1.0) > 8.0;
        let (low, high) = if log {
            (low.max(1.0) / 1.15, high * 1.15)
        } else {
            (
                (low - (high - low) * 0.05).max(0.0),
                high + (high - low) * 0.05,
            )
        };
        Self {
            low,
            high,
            log,
            x,
            width: width.max(1),
        }
    }

    fn scaled(&self, value: f64) -> f64 {
        if self.log {
            let v = value.max(self.low).ln();
            (v - self.low.ln()) / (self.high.ln() - self.low.ln())
        } else {
            (value - self.low) / (self.high - self.low)
        }
    }

    pub fn column(&self, value: f64) -> u16 {
        let fraction = self.scaled(value).clamp(0.0, 1.0);
        self.x + (fraction * f64::from(self.width - 1)).round() as u16
    }

    /// Tick positions with labels that do not overlap.
    pub fn ticks(&self) -> Vec<(u16, String)> {
        let mut out: Vec<(u16, String)> = Vec::new();
        let mut free_from = self.x;
        let candidates: Vec<f64> = if self.log {
            TICKS.to_vec()
        } else {
            let step = crate::stats::duration_step(
                self.high - self.low,
                usize::from(self.width / 9).max(1),
            );
            let first = (self.low / step).ceil() * step;
            (0..200).map(|i| first + step * f64::from(i)).collect()
        };
        for value in candidates {
            if value < self.low || value > self.high {
                continue;
            }
            let label = format::axis_duration(value);
            let column = self.column(value);
            let length = label.chars().count() as u16;
            let start = column.saturating_sub(length / 2).max(self.x);
            if start < free_from || start + length > self.x + self.width {
                continue;
            }
            free_from = start + length + 2;
            out.push((column, label));
        }
        out
    }
}

/// Draws a box plot on one row: whiskers from the 5th to the 95th
/// percentile, the box from the 25th to the 75th, and the median.
pub fn boxplot(buffer: &mut Buffer, y: u16, strip: &Strip, summary: &Summary, color: Color) {
    let (w0, q1, median, q3, w1) = (
        strip.column(summary.p05),
        strip.column(summary.p25),
        strip.column(summary.p50),
        strip.column(summary.p75),
        strip.column(summary.p95),
    );
    let whisker = Style::new().fg(color);
    for x in w0..=w1 {
        put(buffer, x, y, "─", whisker);
    }
    put(buffer, w0, y, "├", whisker);
    put(buffer, w1, y, "┤", whisker);
    for x in q1..=q3 {
        put(buffer, x, y, "█", Style::new().fg(color));
    }
    put(
        buffer,
        median,
        y,
        "┃",
        Style::new()
            .bg(color)
            .fg(Color::Reset)
            .add_modifier(ratatui::style::Modifier::BOLD),
    );
}

/// A tick-labelled axis line under a strip.
pub fn strip_axis(buffer: &mut Buffer, y: u16, strip: &Strip) {
    for (column, label) in strip.ticks() {
        let length = label.chars().count() as u16;
        let start = column.saturating_sub(length / 2).max(strip.x);
        buffer.set_string(start, y, &label, theme::muted());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_switch_to_log_scale_for_wide_ranges() {
        let linear = Strip::new(60.0, 300.0, 0, 50);
        assert!(!linear.log);
        assert!(linear.column(60.0) < linear.column(180.0));
        assert_eq!(linear.column(1e9), 49);
        let log = Strip::new(5.0, 3600.0, 10, 60);
        assert!(log.log);
        let ticks = log.ticks();
        assert!(ticks.len() >= 3, "{ticks:?}");
        assert!(ticks.windows(2).all(|w| w[0].0 < w[1].0));
        assert!(ticks.iter().all(|(c, _)| (10..70).contains(c)));
    }

    #[test]
    fn underlay_keeps_what_is_drawn() {
        let area = Rect::new(0, 0, 3, 1);
        let mut buffer = Buffer::empty(area);
        buffer[(0, 0)].set_symbol("█");
        let mut layer = Buffer::empty(area);
        layer[(0, 0)].set_symbol("⠉");
        layer[(1, 0)].set_symbol("⠉");
        underlay(&mut buffer, &layer);
        assert_eq!(buffer[(0, 0)].symbol(), "█");
        assert_eq!(buffer[(1, 0)].symbol(), "⠉");
        assert_eq!(buffer[(2, 0)].symbol(), " ");
        assert_eq!(lower_block(3), "▃");
        assert_eq!(lower_block(12), "█");
    }
}

//! Colours come from the terminal palette so the desktop theme applies, in
//! light and dark variants alike.

use crate::analysis::Metric;
use ratatui::style::{Color, Modifier, Style};

pub const BUILD: Color = Color::Green;
pub const ACTIVATION: Color = Color::Cyan;
pub const TOTAL: Color = Color::Blue;
pub const TREND: Color = Color::Magenta;
pub const ACCENT: Color = Color::Yellow;
pub const SLOWER: Color = Color::Red;
pub const FASTER: Color = Color::Green;
pub const FAILED: Color = Color::Red;
pub const LOCK: Color = Color::Blue;
pub const DRAG: Color = Color::DarkGray;
/// The two sides of a comparison.
pub const SIDE_A: Color = Color::Blue;
pub const SIDE_B: Color = Color::Magenta;

/// Changes smaller than this read as noise.
const NOTICEABLE: f64 = 0.05;

pub fn muted() -> Style {
    Style::new().add_modifier(Modifier::DIM)
}

pub fn strong() -> Style {
    Style::new().add_modifier(Modifier::BOLD)
}

pub fn border() -> Style {
    muted()
}

pub fn title() -> Style {
    strong()
}

pub fn key() -> Style {
    Style::new().fg(ACCENT).add_modifier(Modifier::BOLD)
}

pub fn metric(metric: Metric) -> Color {
    match metric {
        Metric::Build => BUILD,
        Metric::Activation => ACTIVATION,
        Metric::Total => TOTAL,
    }
}

/// Slower in red, faster in green, small changes muted.
pub fn change(ratio: f64) -> Style {
    if !ratio.is_finite() || ratio.abs() < NOTICEABLE {
        muted()
    } else if ratio > 0.0 {
        Style::new().fg(SLOWER)
    } else {
        Style::new().fg(FASTER)
    }
}

//! The visible part of the chart's x range, kept as fractions of the full
//! range so it survives switching between rebuild order and time.

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Viewport {
    pub start: f64,
    pub end: f64,
}

impl Default for Viewport {
    fn default() -> Self {
        Self::FULL
    }
}

impl Viewport {
    pub const FULL: Self = Self {
        start: 0.0,
        end: 1.0,
    };

    pub fn is_zoomed(&self) -> bool {
        *self != Self::FULL
    }

    pub fn width(&self) -> f64 {
        self.end - self.start
    }

    pub fn reset(&mut self) {
        *self = Self::FULL;
    }

    fn place(&mut self, start: f64, width: f64) {
        let width = width.clamp(f64::EPSILON, 1.0);
        let start = start.clamp(0.0, 1.0 - width);
        *self = Self {
            start,
            end: start + width,
        };
    }

    /// Scales the width by `factor`, keeping `anchor` at the same place on
    /// screen; the width never drops below `minimum`.
    pub fn zoom_around(&mut self, anchor: f64, factor: f64, minimum: f64) {
        let width = (self.width() * factor).clamp(minimum.clamp(f64::EPSILON, 1.0), 1.0);
        let anchor = anchor.clamp(0.0, 1.0);
        let share = if self.width() > 0.0 {
            ((anchor - self.start) / self.width()).clamp(0.0, 1.0)
        } else {
            0.5
        };
        self.place(anchor - share * width, width);
    }

    /// Moves by `by` widths.
    pub fn pan(&mut self, by: f64) {
        self.place(self.start + by * self.width(), self.width());
    }

    /// Centres on `at` unless it is already visible.
    pub fn reveal(&mut self, at: f64) {
        if at < self.start || at > self.end {
            self.center_on(at);
        }
    }

    pub fn center_on(&mut self, at: f64) {
        self.place(at - self.width() / 2.0, self.width());
    }

    /// Shows exactly `a..b`, at least `minimum` wide.
    pub fn select(&mut self, a: f64, b: f64, minimum: f64) {
        let (low, high) = (a.min(b).clamp(0.0, 1.0), a.max(b).clamp(0.0, 1.0));
        let width = (high - low).max(minimum);
        let middle = (low + high) / 2.0;
        self.place(middle - width / 2.0, width);
    }

    /// The window in data coordinates for a full range of `low..high`.
    pub fn window(&self, low: f64, high: f64) -> (f64, f64) {
        let span = high - low;
        (low + self.start * span, low + self.end * span)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zooms_around_an_anchor_and_stays_inside() {
        let mut view = Viewport::FULL;
        view.zoom_around(1.0, 0.5, 0.01);
        assert_eq!(
            view,
            Viewport {
                start: 0.5,
                end: 1.0
            }
        );
        view.zoom_around(1.0, 0.5, 0.01);
        assert_eq!(
            view,
            Viewport {
                start: 0.75,
                end: 1.0
            }
        );
        view.zoom_around(0.8, 0.001, 0.1);
        assert!((view.width() - 0.1).abs() < 1e-12);
        view.zoom_around(0.5, 100.0, 0.1);
        assert_eq!(view, Viewport::FULL);
        assert!(!view.is_zoomed());
    }

    #[test]
    fn pans_reveals_and_selects() {
        let mut view = Viewport {
            start: 0.5,
            end: 0.75,
        };
        view.pan(-1.0);
        assert_eq!(
            view,
            Viewport {
                start: 0.25,
                end: 0.5
            }
        );
        view.pan(-10.0);
        assert_eq!(
            view,
            Viewport {
                start: 0.0,
                end: 0.25
            }
        );
        view.reveal(0.1);
        assert_eq!(view.start, 0.0);
        view.reveal(0.9);
        assert!((view.start - 0.75).abs() < 1e-12 && view.end == 1.0);
        view.select(0.6, 0.2, 0.01);
        assert!((view.start - 0.2).abs() < 1e-12 && (view.end - 0.6).abs() < 1e-12);
        view.select(0.5, 0.5, 0.1);
        assert!((view.width() - 0.1).abs() < 1e-12);
        assert_eq!(
            Viewport {
                start: 0.5,
                end: 1.0
            }
            .window(10.0, 30.0),
            (20.0, 30.0)
        );
    }
}

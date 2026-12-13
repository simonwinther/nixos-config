//! Interactive state and input handling, independent of the terminal.
//!
//! Keys, mouse clicks and clickable header chips all resolve to an [`Action`],
//! so every behaviour can be exercised in tests without a terminal.

use crate::{
    analysis::{Analysis, Filter, Metric},
    format,
    history::{History, LogIndex, Rebuild, RunLog, Timestamp, ToolId},
    stats::Direction,
};
use crossterm::event::{
    Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};
use ratatui::layout::{Position, Rect};
use std::{
    cmp::Ordering,
    fs,
    io::{self, Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    time::{Duration, Instant, SystemTime},
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tab {
    #[default]
    Timeline,
    Statistics,
}

impl Tab {
    pub const ALL: [Self; 2] = [Self::Timeline, Self::Statistics];

    pub fn label(self) -> &'static str {
        match self {
            Self::Timeline => "Timeline",
            Self::Statistics => "Statistics",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum XAxis {
    /// Evenly spaced in rebuild order.
    #[default]
    Sequence,
    /// Positioned by start time.
    Time,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SortKey {
    #[default]
    Started,
    Build,
    Activation,
    Total,
    Tool,
}

impl SortKey {
    pub fn label(self) -> &'static str {
        match self {
            Self::Started => "started",
            Self::Build => "build",
            Self::Activation => "activation",
            Self::Total => "total",
            Self::Tool => "tool",
        }
    }

    fn next(self) -> Self {
        match self {
            Self::Started => Self::Build,
            Self::Build => Self::Activation,
            Self::Activation => Self::Total,
            Self::Total => Self::Tool,
            Self::Tool => Self::Started,
        }
    }
}

/// Rolling-mean windows offered in turn; zero hides the line.
const ROLLING_WINDOWS: [usize; 5] = [5, 10, 20, 0, 3];
const DOUBLE_CLICK: Duration = Duration::from_millis(400);
const STATUS_TIME: Duration = Duration::from_secs(4);
/// Logs are read from their end; a whole Nix build log is rarely needed.
const LOG_TAIL_BYTES: u64 = 4 << 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Quit,
    Close,
    Up(usize),
    Down(usize),
    PageUp,
    PageDown,
    Previous,
    Next,
    First,
    Last,
    NextTab,
    ShowTab(Tab),
    CycleMetric,
    CycleTool,
    CyclePeriod,
    ToggleFailed,
    CycleSort,
    ReverseSort,
    ToggleTimeAxis,
    ToggleLogScale,
    ToggleActivation,
    CycleRolling,
    ZoomIn,
    ZoomOut,
    ResetZoom,
    PanLeft,
    PanRight,
    TogglePin,
    NextOutlier,
    PreviousOutlier,
    OpenLog,
    Help,
    Reload,
}

impl Action {
    pub fn from_key(key: KeyEvent) -> Option<Self> {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        Some(match key.code {
            KeyCode::Char('c') if ctrl => Self::Quit,
            KeyCode::Char('d') if ctrl => Self::PageDown,
            KeyCode::Char('u') if ctrl => Self::PageUp,
            KeyCode::Char('q') => Self::Quit,
            KeyCode::Esc => Self::Close,
            KeyCode::Char('j') | KeyCode::Down => Self::Down(1),
            KeyCode::Char('k') | KeyCode::Up => Self::Up(1),
            KeyCode::Char('h') | KeyCode::Left => Self::Previous,
            KeyCode::Char('l') | KeyCode::Right => Self::Next,
            KeyCode::PageDown | KeyCode::Char('J') => Self::PageDown,
            KeyCode::PageUp | KeyCode::Char('K') => Self::PageUp,
            KeyCode::Char('g') | KeyCode::Home => Self::First,
            KeyCode::Char('G') | KeyCode::End => Self::Last,
            KeyCode::Tab | KeyCode::BackTab => Self::NextTab,
            KeyCode::Char('1') => Self::ShowTab(Tab::Timeline),
            KeyCode::Char('2') => Self::ShowTab(Tab::Statistics),
            KeyCode::Char('m') => Self::CycleMetric,
            KeyCode::Char('f') => Self::CycleTool,
            KeyCode::Char('p') => Self::CyclePeriod,
            KeyCode::Char('x') => Self::ToggleFailed,
            KeyCode::Char('s') => Self::CycleSort,
            KeyCode::Char('S') => Self::ReverseSort,
            KeyCode::Char('t') => Self::ToggleTimeAxis,
            KeyCode::Char('y') => Self::ToggleLogScale,
            KeyCode::Char('a') => Self::ToggleActivation,
            KeyCode::Char('w') => Self::CycleRolling,
            KeyCode::Char('+' | '=') => Self::ZoomIn,
            KeyCode::Char('-' | '_') => Self::ZoomOut,
            KeyCode::Char('0') => Self::ResetZoom,
            KeyCode::Char('[') => Self::PanLeft,
            KeyCode::Char(']') => Self::PanRight,
            KeyCode::Char('b') => Self::TogglePin,
            KeyCode::Char('o') => Self::NextOutlier,
            KeyCode::Char('O') => Self::PreviousOutlier,
            KeyCode::Enter => Self::OpenLog,
            KeyCode::Char('?') => Self::Help,
            KeyCode::Char('r') => Self::Reload,
            _ => return None,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    Info,
    Error,
}

#[derive(Clone, Debug)]
pub struct Status {
    pub text: String,
    pub level: Level,
    expires: Option<Instant>,
}

/// The chart's data-to-cell mapping from the last frame.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Plot {
    pub area: Rect,
    pub x: [f64; 2],
    pub y: [f64; 2],
}

impl Plot {
    /// The data x at the centre of a column, inverting the braille grid's
    /// rounding of two dots per cell.
    pub fn x_at(&self, column: u16) -> f64 {
        let dots = f64::from(self.area.width) * 2.0 - 1.0;
        let dot = f64::from(column.saturating_sub(self.area.x)) * 2.0 + 0.5;
        self.x[0] + (dot / dots.max(1.0)).clamp(0.0, 1.0) * (self.x[1] - self.x[0])
    }

    /// The cell a data point is drawn in, matching the canvas.
    pub fn cell(&self, x: f64, y: f64) -> Option<Position> {
        let [x0, x1] = self.x;
        let [y0, y1] = self.y;
        if !(x0..=x1).contains(&x) || !(y0..=y1).contains(&y) || x1 <= x0 || y1 <= y0 {
            return None;
        }
        let width = f64::from(self.area.width) * 2.0 - 1.0;
        let height = f64::from(self.area.height) * 4.0 - 1.0;
        let dot_x = ((x - x0) * width / (x1 - x0)).round() as u16;
        let dot_y = ((y1 - y) * height / (y1 - y0)).round() as u16;
        Some(Position::new(
            self.area.x + dot_x / 2,
            self.area.y + dot_y / 4,
        ))
    }

    /// The row a y value is drawn on.
    pub fn row(&self, y: f64) -> Option<u16> {
        self.cell(self.x[0], y).map(|p| p.y)
    }
}

/// Screen areas from the last frame, for mouse hit-testing.
#[derive(Clone, Debug, Default)]
pub struct Hits {
    pub plot: Option<Plot>,
    pub table: Rect,
    /// Table rows shown, and the first one's position in the order.
    pub table_rows: usize,
    pub buttons: Vec<(Rect, Action)>,
}

pub struct LogView {
    pub path: PathBuf,
    pub lines: Vec<String>,
    pub truncated: bool,
    pub scroll: usize,
    /// Lines visible in the last frame.
    pub height: usize,
}

impl LogView {
    pub fn open(path: &Path) -> io::Result<Self> {
        let mut file = fs::File::open(path)?;
        let length = file.metadata()?.len();
        let truncated = length > LOG_TAIL_BYTES;
        if truncated {
            file.seek(SeekFrom::Start(length - LOG_TAIL_BYTES))?;
        }
        let mut bytes = Vec::with_capacity(length.min(LOG_TAIL_BYTES) as usize);
        file.read_to_end(&mut bytes)?;
        let text = String::from_utf8_lossy(&bytes);
        let mut lines: Vec<String> = text.lines().map(strip_terminal_codes).collect();
        if truncated && !lines.is_empty() {
            // The first line starts mid-way.
            lines.remove(0);
        }
        Ok(Self {
            path: path.to_owned(),
            scroll: lines.len(),
            lines,
            truncated,
            height: 1,
        })
    }

    fn max_scroll(&self) -> usize {
        self.lines.len().saturating_sub(self.height)
    }

    pub fn top(&self) -> usize {
        self.scroll.min(self.max_scroll())
    }

    fn scroll_by(&mut self, delta: isize) {
        self.scroll = self
            .top()
            .saturating_add_signed(delta)
            .min(self.max_scroll());
    }
}

/// Removes ANSI escape sequences and carriage-return redraws from log lines.
pub fn strip_terminal_codes(line: &str) -> String {
    let line = line
        .rsplit('\r')
        .find(|part| !part.is_empty())
        .unwrap_or("");
    let mut out = String::with_capacity(line.len());
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\u{1b}' => {
                if chars.next_if_eq(&'[').is_some() {
                    // CSI: parameters and intermediates, then one final byte.
                    for c in chars.by_ref() {
                        if ('@'..='~').contains(&c) {
                            break;
                        }
                    }
                } else if chars.next_if_eq(&']').is_some() {
                    // OSC: until BEL or ST.
                    while let Some(c) = chars.next() {
                        if c == '\u{7}' || (c == '\u{1b}' && chars.next_if_eq(&'\\').is_some()) {
                            break;
                        }
                    }
                } else {
                    chars.next();
                }
            }
            '\t' => out.push_str("    "),
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out
}

pub enum Overlay {
    Help,
    Log(Box<LogView>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Flow {
    Redraw,
    Idle,
    Quit,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct FileStamp {
    modified: Option<SystemTime>,
    length: u64,
}

impl FileStamp {
    fn of(path: &Path) -> Option<Self> {
        let metadata = fs::metadata(path).ok()?;
        Some(Self {
            modified: metadata.modified().ok(),
            length: metadata.len(),
        })
    }
}

pub struct App {
    pub path: PathBuf,
    pub history: History,
    logs: Option<LogIndex>,
    pub filter: Filter,
    pub metric: Metric,
    pub rolling_window: usize,
    pub analysis: Analysis,
    /// Positions into `analysis.rows`, in table order.
    pub order: Vec<u32>,
    /// For each row position, its index in `order`.
    rank: Vec<u32>,
    /// Index into `order`.
    pub cursor: usize,
    pub table_offset: usize,
    pub sort: SortKey,
    pub descending: bool,
    pub tab: Tab,
    pub x_axis: XAxis,
    pub log_scale: bool,
    pub show_activation: bool,
    /// Visible part of the x range, as fractions of the full range.
    pub zoom: (f64, f64),
    /// History index of the baseline the selection is compared with.
    pub pinned: Option<u32>,
    pub overlay: Option<Overlay>,
    pub hover: Option<Position>,
    /// Columns where a chart drag started and currently is.
    pub drag: Option<(u16, u16)>,
    last_click: Option<(Instant, usize)>,
    pub status: Option<Status>,
    pub hits: Hits,
    pub now: Timestamp,
    stamp: Option<FileStamp>,
}

impl App {
    pub fn new(path: PathBuf, history: History, filter: Filter) -> Self {
        let stamp = FileStamp::of(&path);
        let mut app = Self {
            path,
            history,
            logs: None,
            filter,
            metric: Metric::Build,
            rolling_window: ROLLING_WINDOWS[0],
            analysis: Analysis::default(),
            order: Vec::new(),
            rank: Vec::new(),
            cursor: 0,
            table_offset: 0,
            sort: SortKey::Started,
            descending: false,
            tab: Tab::Timeline,
            x_axis: XAxis::Sequence,
            log_scale: false,
            show_activation: true,
            zoom: (0.0, 1.0),
            pinned: None,
            overlay: None,
            hover: None,
            drag: None,
            last_click: None,
            status: None,
            hits: Hits::default(),
            now: chrono::Utc::now().timestamp(),
            stamp,
        };
        app.recompute(None);
        app.select_last_started();
        if app.history.diagnostics.malformed > 0 {
            let lines = &app.history.diagnostics.malformed_lines;
            let shown: Vec<String> = lines.iter().map(u32::to_string).collect();
            app.notify(
                Level::Error,
                format!(
                    "Skipped {} malformed line{} (line {})",
                    app.history.diagnostics.malformed,
                    plural(app.history.diagnostics.malformed),
                    shown.join(", ")
                ),
            );
        }
        app
    }

    pub fn load(path: PathBuf, filter: Filter) -> io::Result<Self> {
        let history = History::load(&path)?;
        Ok(Self::new(path, history, filter))
    }

    /// Recomputes derived data, keeping the selection on the same rebuild.
    fn recompute(&mut self, keep: Option<u32>) {
        self.analysis = Analysis::new(
            &self.history,
            &self.filter,
            self.metric,
            self.rolling_window,
            self.now,
        );
        self.sort_rows();
        match keep.and_then(|index| self.analysis.position(index)) {
            Some(position) => self.cursor = self.rank[position] as usize,
            None => self.select_last_started(),
        }
        if self
            .pinned
            .is_some_and(|i| self.analysis.position(i).is_none())
        {
            self.pinned = None;
        }
    }

    fn sort_rows(&mut self) {
        let rows = &self.analysis.rows;
        let rebuilds = &self.history.rebuilds;
        let rebuild = |position: &u32| &rebuilds[rows[*position as usize] as usize];
        let descending = self.descending;
        let directed = |ordering: Ordering| {
            if descending {
                ordering.reverse()
            } else {
                ordering
            }
        };
        // Stable sorts keep equal rows in chronological order.
        let mut order: Vec<u32> = (0..rows.len() as u32).collect();
        match self.sort {
            SortKey::Started => {
                if descending {
                    order.reverse();
                }
            }
            SortKey::Tool => order.sort_by(|a, b| directed(rebuild(a).tool.cmp(&rebuild(b).tool))),
            SortKey::Build | SortKey::Activation | SortKey::Total => {
                let metric = match self.sort {
                    SortKey::Build => Metric::Build,
                    SortKey::Activation => Metric::Activation,
                    _ => Metric::Total,
                };
                order.sort_by(|a, b| {
                    match (metric.value(rebuild(a)), metric.value(rebuild(b))) {
                        (Some(x), Some(y)) => directed(x.total_cmp(&y)),
                        // Rebuilds without the value come last either way.
                        (x, y) => y.is_some().cmp(&x.is_some()),
                    }
                });
            }
        }
        self.rank = vec![0; order.len()];
        for (index, &position) in order.iter().enumerate() {
            self.rank[position as usize] = index as u32;
        }
        self.order = order;
    }

    fn select_last_started(&mut self) {
        self.cursor = self.rank.last().map_or(0, |&index| index as usize);
    }

    pub fn is_empty(&self) -> bool {
        self.order.is_empty()
    }

    /// Position of the selection in `analysis.rows`.
    pub fn selected_position(&self) -> Option<usize> {
        self.order.get(self.cursor).map(|&p| p as usize)
    }

    pub fn selected_index(&self) -> Option<u32> {
        self.selected_position().map(|p| self.analysis.rows[p])
    }

    pub fn selected(&self) -> Option<&Rebuild> {
        self.selected_index()
            .map(|index| &self.history.rebuilds[index as usize])
    }

    pub fn rebuild_at(&self, position: usize) -> &Rebuild {
        &self.history.rebuilds[self.analysis.rows[position] as usize]
    }

    pub fn tool_name(&self, tool: ToolId) -> &str {
        self.history.tool_name(tool)
    }

    /// The run's log, scanning the state directory on first use.
    pub fn log_for(&mut self, started: Timestamp) -> Option<&RunLog> {
        let dir = self.path.parent().unwrap_or(Path::new("."));
        self.logs
            .get_or_insert_with(|| LogIndex::scan(dir))
            .get(started)
    }

    pub fn notify(&mut self, level: Level, text: impl Into<String>) {
        self.status = Some(Status {
            text: text.into(),
            level,
            expires: Some(Instant::now() + STATUS_TIME),
        });
    }

    // ── Chart geometry ───────────────────────────────────────────────────

    pub fn x_of(&self, position: usize) -> f64 {
        match self.x_axis {
            XAxis::Sequence => position as f64,
            XAxis::Time => self.rebuild_at(position).started as f64,
        }
    }

    /// The x range of all rows, widened when they all share one x.
    pub fn full_x_range(&self) -> (f64, f64) {
        let Some(last) = self.analysis.rows.len().checked_sub(1) else {
            return (0.0, 1.0);
        };
        let (low, high) = (self.x_of(0), self.x_of(last));
        if high > low {
            return (low, high);
        }
        let pad = match self.x_axis {
            XAxis::Sequence => 1.0,
            XAxis::Time => 1800.0,
        };
        (low - pad, high + pad)
    }

    pub fn x_window(&self) -> (f64, f64) {
        let (low, high) = self.full_x_range();
        let span = high - low;
        (low + self.zoom.0 * span, low + self.zoom.1 * span)
    }

    /// Row positions whose x lies in the visible window.
    pub fn visible_positions(&self) -> std::ops::Range<usize> {
        let (low, high) = self.x_window();
        let n = self.analysis.rows.len();
        let start = partition(n, |p| self.x_of(p) < low);
        let end = partition(n, |p| self.x_of(p) <= high);
        start..end.max(start)
    }

    /// The row whose x is nearest to `x`.
    pub fn nearest_position(&self, x: f64) -> Option<usize> {
        let n = self.analysis.rows.len();
        if n == 0 {
            return None;
        }
        let after = partition(n, |p| self.x_of(p) < x).min(n - 1);
        let before = after.saturating_sub(1);
        Some(
            if (self.x_of(before) - x).abs() <= (self.x_of(after) - x).abs() {
                before
            } else {
                after
            },
        )
    }

    fn fraction_of(&self, x: f64) -> f64 {
        let (low, high) = self.full_x_range();
        (x - low) / (high - low)
    }

    fn zoom_around(&mut self, anchor: f64, factor: f64) {
        let (low, high) = self.zoom;
        // At least two rebuilds (or two hours) stay visible.
        let (full_low, full_high) = self.full_x_range();
        let minimum = match self.x_axis {
            XAxis::Sequence => 2.0,
            XAxis::Time => 7200.0,
        } / (full_high - full_low);
        let width = ((high - low) * factor).clamp(minimum.min(1.0), 1.0);
        let anchor = anchor.clamp(0.0, 1.0);
        let share = if high > low {
            (anchor - low) / (high - low)
        } else {
            0.5
        };
        let start = (anchor - share * width).clamp(0.0, 1.0 - width);
        self.zoom = (start, start + width);
    }

    fn pan(&mut self, by: f64) {
        let width = self.zoom.1 - self.zoom.0;
        let start = (self.zoom.0 + by * width).clamp(0.0, 1.0 - width);
        self.zoom = (start, start + width);
    }

    /// Pans the zoomed chart so the selection stays in view.
    fn reveal_selection(&mut self) {
        let Some(position) = self.selected_position() else {
            return;
        };
        let at = self.fraction_of(self.x_of(position));
        let (low, high) = self.zoom;
        let width = high - low;
        if at < low || at > high {
            let start = (at - width / 2.0).clamp(0.0, 1.0 - width);
            self.zoom = (start, start + width);
        }
    }

    // ── Input ────────────────────────────────────────────────────────────

    pub fn handle(&mut self, event: Event) -> Flow {
        match event {
            Event::Key(key) if key.kind != KeyEventKind::Release => {
                if let Some(flow) = self.handle_overlay_key(key) {
                    return flow;
                }
                match Action::from_key(key) {
                    Some(action) => self.apply(action),
                    None => Flow::Idle,
                }
            }
            Event::Mouse(mouse) => self.handle_mouse(mouse),
            Event::Resize(..) | Event::FocusGained => Flow::Redraw,
            _ => Flow::Idle,
        }
    }

    fn handle_overlay_key(&mut self, key: KeyEvent) -> Option<Flow> {
        let overlay = self.overlay.as_mut()?;
        let close = matches!(key.code, KeyCode::Esc | KeyCode::Char('q'));
        match overlay {
            Overlay::Help => {}
            Overlay::Log(log) => {
                let page = log.height.max(2) as isize - 1;
                match key.code {
                    KeyCode::Char('j') | KeyCode::Down => log.scroll_by(1),
                    KeyCode::Char('k') | KeyCode::Up => log.scroll_by(-1),
                    KeyCode::PageDown | KeyCode::Char(' ') => log.scroll_by(page),
                    KeyCode::PageUp => log.scroll_by(-page),
                    KeyCode::Char('d') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                        log.scroll_by(page / 2)
                    }
                    KeyCode::Char('u') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                        log.scroll_by(-page / 2)
                    }
                    KeyCode::Char('g') | KeyCode::Home => log.scroll = 0,
                    KeyCode::Char('G') | KeyCode::End => log.scroll = log.lines.len(),
                    KeyCode::Char('c') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                        return Some(Flow::Quit);
                    }
                    _ if close || key.code == KeyCode::Enter => {}
                    _ => return Some(Flow::Idle),
                }
                if !(close || key.code == KeyCode::Enter) {
                    return Some(Flow::Redraw);
                }
            }
        }
        self.overlay = None;
        Some(Flow::Redraw)
    }

    pub fn apply(&mut self, action: Action) -> Flow {
        let keep = self.selected_index();
        match action {
            Action::Quit => return Flow::Quit,
            Action::Close if self.overlay.is_some() => self.overlay = None,
            Action::Close if self.zoom != (0.0, 1.0) => self.zoom = (0.0, 1.0),
            Action::Close => return Flow::Quit,
            Action::Up(n) => self.move_cursor(-(n as isize)),
            Action::Down(n) => self.move_cursor(n as isize),
            Action::PageUp => self.move_cursor(-(self.page() as isize)),
            Action::PageDown => self.move_cursor(self.page() as isize),
            Action::First => self.move_cursor(isize::MIN / 2),
            Action::Last => self.move_cursor(isize::MAX / 2),
            Action::Previous => self.step_in_time(-1),
            Action::Next => self.step_in_time(1),
            Action::NextTab => {
                self.tab = match self.tab {
                    Tab::Timeline => Tab::Statistics,
                    Tab::Statistics => Tab::Timeline,
                }
            }
            Action::ShowTab(tab) => self.tab = tab,
            Action::CycleMetric => {
                self.metric = self.metric.next();
                self.recompute(keep);
            }
            Action::CycleTool => {
                let tools = self.history.tools.len();
                self.filter.tool = match self.filter.tool {
                    None => Some(ToolId(0)),
                    Some(ToolId(i)) if usize::from(i) + 1 < tools => Some(ToolId(i + 1)),
                    Some(_) => None,
                };
                self.zoom = (0.0, 1.0);
                self.recompute(keep);
            }
            Action::CyclePeriod => {
                self.filter.period = self.filter.period.next();
                self.zoom = (0.0, 1.0);
                self.recompute(keep);
            }
            Action::ToggleFailed => {
                self.filter.include_failed = !self.filter.include_failed;
                self.recompute(keep);
            }
            Action::CycleSort => {
                self.sort = self.sort.next();
                // Durations read best slowest first; dates and tools in order.
                self.descending = matches!(
                    self.sort,
                    SortKey::Build | SortKey::Activation | SortKey::Total
                );
                self.recompute(keep);
            }
            Action::ReverseSort => {
                self.descending = !self.descending;
                self.recompute(keep);
            }
            Action::ToggleTimeAxis => {
                self.x_axis = match self.x_axis {
                    XAxis::Sequence => XAxis::Time,
                    XAxis::Time => XAxis::Sequence,
                };
                self.zoom = (0.0, 1.0);
            }
            Action::ToggleLogScale => self.log_scale = !self.log_scale,
            Action::ToggleActivation => self.show_activation = !self.show_activation,
            Action::CycleRolling => {
                let index = ROLLING_WINDOWS
                    .iter()
                    .position(|w| *w == self.rolling_window)
                    .map_or(0, |i| (i + 1) % ROLLING_WINDOWS.len());
                self.rolling_window = ROLLING_WINDOWS[index];
                self.recompute(keep);
            }
            Action::ZoomIn | Action::ZoomOut => {
                let anchor = self
                    .selected_position()
                    .map_or(0.5, |p| self.fraction_of(self.x_of(p)));
                let factor = if action == Action::ZoomIn { 0.5 } else { 2.0 };
                self.zoom_around(anchor, factor);
            }
            Action::ResetZoom => self.zoom = (0.0, 1.0),
            Action::PanLeft => self.pan(-0.25),
            Action::PanRight => self.pan(0.25),
            Action::TogglePin => {
                self.pinned = if self.pinned == keep { None } else { keep };
                if let Some(rebuild) = self.pinned.map(|i| &self.history.rebuilds[i as usize]) {
                    let when = format::time(rebuild.started, "%a %d %b %H:%M");
                    self.notify(Level::Info, format!("Baseline: rebuild of {when}"));
                }
            }
            Action::NextOutlier => self.jump_to_outlier(1),
            Action::PreviousOutlier => self.jump_to_outlier(-1),
            Action::OpenLog => self.open_log(),
            Action::Help => self.overlay = Some(Overlay::Help),
            Action::Reload => self.reload(true),
        }
        Flow::Redraw
    }

    fn page(&self) -> usize {
        self.hits.table_rows.max(2) - 1
    }

    fn move_cursor(&mut self, by: isize) {
        if self.order.is_empty() {
            return;
        }
        let last = self.order.len() as isize - 1;
        self.cursor = (self.cursor as isize).saturating_add(by).clamp(0, last) as usize;
        self.reveal_selection();
    }

    /// Moves to the chronologically adjacent rebuild, whatever the sort.
    fn step_in_time(&mut self, by: isize) {
        let Some(position) = self.selected_position() else {
            return;
        };
        let last = self.rank.len() as isize - 1;
        let target = (position as isize + by).clamp(0, last) as usize;
        self.select_position(target);
    }

    pub fn select_position(&mut self, position: usize) {
        if let Some(&index) = self.rank.get(position) {
            self.cursor = index as usize;
            self.reveal_selection();
        }
    }

    fn jump_to_outlier(&mut self, direction: isize) {
        let Some(start) = self.selected_position() else {
            return;
        };
        let outliers = &self.analysis.outliers;
        let n = outliers.len() as isize;
        let found = (1..=n)
            .map(|step| (start as isize + direction * step).rem_euclid(n) as usize)
            .find(|&p| outliers[p].is_some());
        match found {
            Some(position) => {
                let kind = match outliers[position].map(|o| o.direction) {
                    Some(Direction::Fast) => "unusually fast",
                    _ => "unusually slow",
                };
                self.select_position(position);
                self.notify(
                    Level::Info,
                    format!("Outlier: {kind} {}", self.metric.label()),
                );
            }
            None => self.notify(
                Level::Info,
                format!("No {} outliers in this view", self.metric.label()),
            ),
        }
    }

    fn open_log(&mut self) {
        let Some(rebuild) = self.selected().cloned() else {
            return;
        };
        let Some(path) = self.log_for(rebuild.started).map(|log| log.path.clone()) else {
            let tool = self.tool_name(rebuild.tool).to_owned();
            self.notify(
                Level::Info,
                format!("No log for this rebuild ({tool} runs keep no log here)"),
            );
            return;
        };
        match LogView::open(&path) {
            Ok(view) => self.overlay = Some(Overlay::Log(Box::new(view))),
            Err(error) => self.notify(Level::Error, format!("{}: {error}", path.display())),
        }
    }

    fn handle_mouse(&mut self, mouse: MouseEvent) -> Flow {
        let at = Position::new(mouse.column, mouse.row);
        if let Some(Overlay::Log(log)) = &mut self.overlay {
            match mouse.kind {
                MouseEventKind::ScrollDown => log.scroll_by(3),
                MouseEventKind::ScrollUp => log.scroll_by(-3),
                _ => return Flow::Idle,
            }
            return Flow::Redraw;
        }
        if self.overlay.is_some() {
            if matches!(mouse.kind, MouseEventKind::Down(_)) {
                self.overlay = None;
                return Flow::Redraw;
            }
            return Flow::Idle;
        }
        let plot = self.hits.plot.filter(|p| p.area.contains(at));
        let in_table = self.hits.table.contains(at);
        match mouse.kind {
            MouseEventKind::Moved => {
                let hover = plot.map(|_| at);
                if hover == self.hover {
                    return Flow::Idle;
                }
                self.hover = hover;
            }
            MouseEventKind::ScrollDown | MouseEventKind::ScrollUp => {
                let down = mouse.kind == MouseEventKind::ScrollDown;
                if let Some(plot) = plot {
                    let anchor = self.fraction_of(plot.x_at(at.x));
                    self.zoom_around(anchor, if down { 2.0 } else { 0.5 });
                } else {
                    self.move_cursor(if down { 1 } else { -1 });
                }
            }
            MouseEventKind::Down(MouseButton::Left) => {
                if let Some(&(_, action)) = self.hits.buttons.iter().find(|(r, _)| r.contains(at)) {
                    return self.apply(action);
                }
                if plot.is_some() {
                    self.drag = Some((at.x, at.x));
                } else if in_table {
                    self.click_row(at.y);
                } else {
                    return Flow::Idle;
                }
            }
            MouseEventKind::Drag(MouseButton::Left) => {
                let Some((start, _)) = self.drag else {
                    return Flow::Idle;
                };
                let Some(plot) = self.hits.plot else {
                    return Flow::Idle;
                };
                let right = plot.area.right().saturating_sub(1);
                self.drag = Some((start, at.x.clamp(plot.area.x, right)));
            }
            MouseEventKind::Up(MouseButton::Left) => {
                let (Some((start, end)), Some(plot)) = (self.drag.take(), self.hits.plot) else {
                    return Flow::Idle;
                };
                if start.abs_diff(end) >= 2 {
                    let (a, b) = (
                        self.fraction_of(plot.x_at(start.min(end))),
                        self.fraction_of(plot.x_at(start.max(end))),
                    );
                    self.zoom = (a.clamp(0.0, 1.0), b.clamp(0.0, 1.0));
                    let minimum = self.zoom.0 + 1e-6;
                    if self.zoom.1 < minimum {
                        self.zoom.1 = minimum;
                    }
                } else if let Some(position) = self.nearest_visible(plot.x_at(end)) {
                    self.select_position(position);
                }
            }
            _ => return Flow::Idle,
        }
        Flow::Redraw
    }

    /// The nearest row inside the zoom window, so a click never jumps off-screen.
    pub fn nearest_visible(&self, x: f64) -> Option<usize> {
        let visible = self.visible_positions();
        let nearest = self.nearest_position(x)?;
        Some(nearest.clamp(
            visible.start,
            visible.end.saturating_sub(1).max(visible.start),
        ))
    }

    fn click_row(&mut self, y: u16) {
        let row = usize::from(y.saturating_sub(self.hits.table.y));
        let index = self.table_offset + row;
        if index >= self.order.len() {
            return;
        }
        let now = Instant::now();
        let double = self
            .last_click
            .is_some_and(|(at, i)| i == index && now.duration_since(at) < DOUBLE_CLICK);
        self.cursor = index;
        self.reveal_selection();
        if double {
            self.last_click = None;
            self.open_log();
        } else {
            self.last_click = Some((now, index));
        }
    }

    // ── Time ─────────────────────────────────────────────────────────────

    /// Expires the status line and reloads a changed history file.
    pub fn tick(&mut self) -> Flow {
        let mut flow = Flow::Idle;
        if let Some(Status {
            expires: Some(at), ..
        }) = &self.status
            && Instant::now() >= *at
        {
            self.status = None;
            flow = Flow::Redraw;
        }
        let stamp = FileStamp::of(&self.path);
        if stamp.is_some() && stamp != self.stamp {
            self.reload(false);
            flow = Flow::Redraw;
        }
        flow
    }

    /// Rereads the history; a failure keeps the data already shown.
    pub fn reload(&mut self, requested: bool) {
        self.stamp = FileStamp::of(&self.path);
        let history = match History::load(&self.path) {
            Ok(history) if history.successful_builds() > 0 => history,
            Ok(_) => {
                return self.notify(
                    Level::Error,
                    format!("No successful timed builds yet: {}", self.path.display()),
                );
            }
            Err(error) => {
                return self.notify(Level::Error, format!("{}: {error}", self.path.display()));
            }
        };
        let following_latest = self
            .selected_position()
            .is_none_or(|p| p + 1 == self.analysis.rows.len());
        let selected = self.selected().map(|r| (r.started, r.line));
        let pinned = self
            .pinned
            .map(|i| &self.history.rebuilds[i as usize])
            .map(|r| (r.started, r.line));
        let find = |history: &History, key: Option<(Timestamp, u32)>| {
            let (started, line) = key?;
            history
                .rebuilds
                .iter()
                .position(|r| r.started == started && r.line == line)
                .map(|i| i as u32)
        };
        let added = history
            .rebuilds
            .len()
            .saturating_sub(self.history.rebuilds.len());
        let keep = if following_latest {
            None
        } else {
            find(&history, selected)
        };
        self.pinned = find(&history, pinned);
        self.history = history;
        self.logs = None;
        self.now = chrono::Utc::now().timestamp();
        self.recompute(keep);
        if requested || added > 0 {
            let text = match added {
                0 => "Reloaded".to_owned(),
                n => format!("Reloaded: {n} new rebuild{}", plural(n)),
            };
            self.notify(Level::Info, text);
        }
    }
}

fn plural(n: usize) -> &'static str {
    if n == 1 { "" } else { "s" }
}

/// The first position in `0..n` where `before` is false, for a predicate
/// that is true for a prefix.
fn partition(n: usize, before: impl Fn(usize) -> bool) -> usize {
    let (mut low, mut high) = (0, n);
    while low < high {
        let middle = low + (high - low) / 2;
        if before(middle) {
            low = middle + 1;
        } else {
            high = middle;
        }
    }
    low
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::{SAMPLE, sample_app};

    fn key(code: KeyCode) -> Event {
        Event::Key(code.into())
    }

    fn mouse(kind: MouseEventKind, column: u16, row: u16) -> Event {
        Event::Mouse(MouseEvent {
            kind,
            column,
            row,
            modifiers: KeyModifiers::NONE,
        })
    }

    #[test]
    fn starts_on_the_latest_rebuild_and_navigates() {
        let mut app = sample_app("navigate", SAMPLE);
        assert_eq!(app.selected().unwrap().seconds, 90);
        app.handle(key(KeyCode::Char('g')));
        assert_eq!(app.selected().unwrap().seconds, 622);
        app.handle(key(KeyCode::Char('j')));
        assert_eq!(app.selected().unwrap().seconds, 45);
        app.handle(key(KeyCode::End));
        app.handle(key(KeyCode::Down));
        assert_eq!(app.selected().unwrap().seconds, 90);
        assert_eq!(app.handle(key(KeyCode::Char('q'))), Flow::Quit);
    }

    #[test]
    fn sorting_keeps_the_selection_and_time_steps_stay_chronological() {
        let mut app = sample_app("sort", SAMPLE);
        app.handle(key(KeyCode::Char('g')));
        app.handle(key(KeyCode::Char('s')));
        assert_eq!(app.sort, SortKey::Build);
        assert!(app.descending);
        assert_eq!(app.selected().unwrap().seconds, 622);
        assert_eq!(app.cursor, 0);
        let order: Vec<u32> = app
            .order
            .iter()
            .map(|&p| app.rebuild_at(p as usize).seconds)
            .collect();
        assert_eq!(order, [622, 90, 45]);
        // Right arrow follows time, not the table.
        app.handle(key(KeyCode::Right));
        assert_eq!(app.selected().unwrap().seconds, 45);
        app.handle(key(KeyCode::Char('S')));
        let order: Vec<u32> = app
            .order
            .iter()
            .map(|&p| app.rebuild_at(p as usize).seconds)
            .collect();
        assert_eq!(order, [45, 90, 622]);
        assert_eq!(app.selected().unwrap().seconds, 45);
    }

    #[test]
    fn missing_values_sort_last_in_both_directions() {
        let mut app = sample_app("sort-missing", SAMPLE);
        for _ in 0..2 {
            app.handle(key(KeyCode::Char('s')));
        }
        assert_eq!(app.sort, SortKey::Activation);
        let last = app.rebuild_at(*app.order.last().unwrap() as usize);
        assert_eq!(last.activation, None);
        app.handle(key(KeyCode::Char('S')));
        let last = app.rebuild_at(*app.order.last().unwrap() as usize);
        assert_eq!(last.activation, None);
    }

    #[test]
    fn filters_recompute_and_preserve_selection() {
        let mut app = sample_app("filters", SAMPLE);
        app.handle(key(KeyCode::Char('x')));
        assert_eq!(app.analysis.rows.len(), 4);
        assert_eq!(app.selected().unwrap().seconds, 90);
        app.handle(key(KeyCode::Char('f')));
        assert_eq!(app.analysis.rows.len(), 3);
        app.handle(key(KeyCode::Char('f')));
        assert_eq!(app.analysis.rows.len(), 1);
        assert_eq!(app.selected().unwrap().seconds, 90);
        app.handle(key(KeyCode::Char('f')));
        assert_eq!(app.filter.tool, None);
        app.handle(key(KeyCode::Char('m')));
        assert_eq!(app.metric, Metric::Activation);
    }

    #[test]
    fn zoom_pan_and_reset() {
        let mut text = String::new();
        for day in 1..=30 {
            text += &format!("2026-11-{day:02}T10:00:00Z,build,{},0\n", 60 + day);
        }
        let mut app = sample_app("zoom", &text);
        app.handle(key(KeyCode::Char('+')));
        assert_eq!(app.zoom, (0.5, 1.0));
        app.handle(key(KeyCode::Char('+')));
        assert_eq!(app.zoom, (0.75, 1.0));
        assert_eq!(app.visible_positions(), 22..30);
        app.handle(key(KeyCode::Char('[')));
        assert!(app.zoom.0 < 0.75);
        // Selecting the first rebuild pans it into view.
        app.handle(key(KeyCode::Char('g')));
        assert_eq!(app.zoom.0, 0.0);
        app.handle(key(KeyCode::Esc));
        assert_eq!(app.zoom, (0.0, 1.0));
        for _ in 0..20 {
            app.handle(key(KeyCode::Char('+')));
        }
        assert!(app.visible_positions().len() >= 2);
        app.handle(key(KeyCode::Char('0')));
        assert_eq!(app.zoom, (0.0, 1.0));
    }

    #[test]
    fn mouse_selects_zooms_and_drags_on_the_chart() {
        let mut text = String::new();
        for day in 1..=21 {
            text += &format!("2026-11-{day:02}T10:00:00Z,build,{},0\n", 60 + day);
        }
        let mut app = sample_app("mouse", &text);
        app.hits.plot = Some(Plot {
            area: Rect::new(10, 2, 41, 10),
            x: [0.0, 20.0],
            y: [0.0, 100.0],
        });
        app.handle(mouse(MouseEventKind::Down(MouseButton::Left), 10, 5));
        app.handle(mouse(MouseEventKind::Up(MouseButton::Left), 10, 5));
        assert_eq!(app.selected_position(), Some(0));
        app.handle(mouse(MouseEventKind::Down(MouseButton::Left), 30, 5));
        app.handle(mouse(MouseEventKind::Up(MouseButton::Left), 30, 5));
        assert_eq!(app.selected_position(), Some(10));
        app.handle(mouse(MouseEventKind::Down(MouseButton::Left), 20, 5));
        app.handle(mouse(MouseEventKind::Drag(MouseButton::Left), 40, 5));
        app.handle(mouse(MouseEventKind::Up(MouseButton::Left), 40, 5));
        assert!((app.zoom.0 - 0.25).abs() < 0.05 && (app.zoom.1 - 0.75).abs() < 0.05);
        app.handle(key(KeyCode::Char('0')));
        app.handle(mouse(MouseEventKind::ScrollUp, 50, 5));
        assert!(app.zoom.1 > 0.99 && app.zoom.0 > 0.4, "{:?}", app.zoom);
        assert_eq!(
            app.handle(mouse(MouseEventKind::Moved, 20, 5)),
            Flow::Redraw
        );
        assert_eq!(app.handle(mouse(MouseEventKind::Moved, 20, 5)), Flow::Idle);
    }

    #[test]
    fn table_clicks_and_buttons() {
        let mut app = sample_app("clicks", SAMPLE);
        app.hits.table = Rect::new(0, 20, 80, 5);
        app.handle(mouse(MouseEventKind::Down(MouseButton::Left), 5, 20));
        assert_eq!(app.cursor, 0);
        app.hits.buttons = vec![(Rect::new(0, 0, 10, 1), Action::CycleMetric)];
        app.handle(mouse(MouseEventKind::Down(MouseButton::Left), 3, 0));
        assert_eq!(app.metric, Metric::Activation);
    }

    #[test]
    fn pins_a_baseline_and_finds_outliers() {
        let mut text = String::new();
        for day in 1..=20 {
            let seconds = if day == 7 { 5000 } else { 60 + day };
            text += &format!("2026-11-{day:02}T10:00:00Z,build,{seconds},0\n");
        }
        let mut app = sample_app("outliers", &text);
        app.handle(key(KeyCode::Char('b')));
        assert_eq!(app.pinned, app.selected_index());
        app.handle(key(KeyCode::Char('o')));
        assert_eq!(app.selected().unwrap().seconds, 5000);
        app.handle(key(KeyCode::Char('O')));
        assert_eq!(app.selected().unwrap().seconds, 5000);
        app.handle(key(KeyCode::Char('b')));
        app.handle(key(KeyCode::Char('b')));
        assert_eq!(app.pinned, None);
    }

    #[test]
    fn reload_follows_new_rebuilds_and_survives_bad_files() {
        let mut app = sample_app("reload", SAMPLE);
        let mut text = SAMPLE.to_owned();
        text += "2026-11-05T10:00:00Z,build,33,0,nh\n";
        fs::write(&app.path, &text).unwrap();
        app.reload(false);
        assert_eq!(app.selected().unwrap().seconds, 33);
        assert!(app.status.as_ref().unwrap().text.contains("1 new rebuild"));
        app.handle(key(KeyCode::Char('g')));
        text += "2026-11-06T10:00:00Z,build,34,0,nh\n";
        fs::write(&app.path, &text).unwrap();
        app.reload(false);
        assert_eq!(app.selected().unwrap().seconds, 622);
        fs::write(&app.path, "2026-11-02T17:00:00Z,build,5,1\n").unwrap();
        app.handle(key(KeyCode::Char('r')));
        assert_eq!(app.status.as_ref().unwrap().level, Level::Error);
        assert_eq!(app.history.successful_builds(), 5);
        fs::remove_file(&app.path).unwrap();
        app.reload(true);
        assert_eq!(app.status.as_ref().unwrap().level, Level::Error);
    }

    #[test]
    fn opens_logs_and_strips_terminal_codes() {
        let mut app = sample_app("logs", SAMPLE);
        app.handle(key(KeyCode::Char('g')));
        let started = app.selected().unwrap().started;
        let stamp = crate::history::log_stamp(started).unwrap();
        let log = app.path.with_file_name(format!("{stamp}-42.log"));
        fs::write(&log, "one\n\u{1b}[31merror:\u{1b}[0m two\r\nthree\rfour\n").unwrap();
        app.handle(key(KeyCode::Enter));
        let Some(Overlay::Log(view)) = &app.overlay else {
            panic!("log not opened: {:?}", app.status.as_ref().map(|s| &s.text));
        };
        assert_eq!(view.lines, ["one", "error: two", "four"]);
        app.handle(key(KeyCode::Char('k')));
        app.handle(key(KeyCode::Esc));
        assert!(app.overlay.is_none());
        app.handle(key(KeyCode::Char('G')));
        app.handle(key(KeyCode::Enter));
        assert!(app.overlay.is_none());
        assert!(app.status.as_ref().unwrap().text.contains("No log"));
        fs::remove_file(log).unwrap();
    }

    #[test]
    fn strips_osc_and_tabs() {
        assert_eq!(
            strip_terminal_codes("\u{1b}]8;;http://x\u{1b}\\link\u{1b}]8;;\u{7}\tend"),
            "link    end"
        );
    }
}

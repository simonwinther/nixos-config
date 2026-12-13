//! Interactive state and input handling, independent of the terminal.
//!
//! Keys, mouse clicks and clickable header chips all resolve to an
//! [`Action`], so every behaviour can be exercised in tests without a
//! terminal. Drawing reads the state and reports back what it laid out in
//! [`Hits`], which mouse input is tested against.

mod keymap;
mod log_view;
mod prompt;
mod viewport;

pub use keymap::{BINDINGS, Binding, Group, Key, key_for};
pub use log_view::{LogFlow, LogView, Search, is_error};
pub use prompt::{Edit, Prompt};
pub use viewport::Viewport;

use crate::{
    analysis::{Analysis, Filter, Metric, Query, Smoother},
    compare::{self, Comparison, Versus},
    format,
    history::{History, Rebuild, Timestamp, ToolId},
    logs::{self, Enricher, Facts, LogIndex, RunLog, Update},
    stats::Direction,
};
use crossterm::event::{
    Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};
use ratatui::layout::{Position, Rect};
use std::{
    cell::OnceCell,
    cmp::Ordering,
    fs, io,
    path::{Path, PathBuf},
    time::{Duration, Instant, SystemTime},
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tab {
    #[default]
    Timeline,
    Statistics,
    Compare,
}

impl Tab {
    pub const ALL: [Self; 3] = [Self::Timeline, Self::Statistics, Self::Compare];

    pub fn label(self) -> &'static str {
        match self {
            Self::Timeline => "Timeline",
            Self::Statistics => "Statistics",
            Self::Compare => "Compare",
        }
    }

    fn step(self, by: isize) -> Self {
        let index = Self::ALL.iter().position(|t| *t == self).unwrap_or(0) as isize;
        Self::ALL[(index + by).rem_euclid(Self::ALL.len() as isize) as usize]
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
pub enum ChartStyle {
    /// Bars while every rebuild gets a column, lines beyond that.
    #[default]
    Auto,
    Bars,
    Lines,
    Dots,
}

impl ChartStyle {
    pub fn next(self) -> Self {
        match self {
            Self::Auto => Self::Bars,
            Self::Bars => Self::Lines,
            Self::Lines => Self::Dots,
            Self::Dots => Self::Auto,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Bars => "bars",
            Self::Lines => "lines",
            Self::Dots => "dots",
        }
    }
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
            Self::Started => "date",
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

    fn metric(self) -> Option<Metric> {
        match self {
            Self::Build => Some(Metric::Build),
            Self::Activation => Some(Metric::Activation),
            Self::Total => Some(Metric::Total),
            Self::Started | Self::Tool => None,
        }
    }

    /// Durations read best slowest first; dates and tools in order.
    fn natural_descending(self) -> bool {
        self.metric().is_some()
    }
}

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
    PreviousTab,
    ShowTab(Tab),
    CycleMetric,
    CycleTool,
    CyclePeriod,
    ToggleFailed,
    CycleSort,
    ReverseSort,
    SortBy(SortKey),
    ToggleTimeAxis,
    ToggleLogScale,
    ToggleActivation,
    CycleChart,
    NextSmoother,
    PreviousSmoother,
    ZoomIn,
    ZoomOut,
    ResetZoom,
    PanLeft,
    PanRight,
    TogglePin,
    NextOutlier,
    PreviousOutlier,
    NextFailure,
    PreviousFailure,
    OpenLog,
    Inspect,
    Filter,
    CycleVersus,
    Help,
    Reload,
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
    expires: Instant,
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

    /// The cell a data point is drawn in, matching the braille canvas.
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

    /// The column an x value falls in.
    pub fn column(&self, x: f64) -> Option<u16> {
        let [x0, x1] = self.x;
        if !(x0..=x1).contains(&x) || x1 <= x0 {
            return None;
        }
        let width = f64::from(self.area.width) * 2.0 - 1.0;
        Some(self.area.x + ((x - x0) * width / (x1 - x0)).round() as u16 / 2)
    }

    /// The row a y value is drawn on.
    pub fn row(&self, y: f64) -> Option<u16> {
        self.cell(self.x[0], y).map(|p| p.y)
    }
}

/// What the last frame laid out, for mouse hit-testing and scrolling.
#[derive(Clone, Debug, Default)]
pub struct Hits {
    pub plot: Option<Plot>,
    /// The overview strip under a zoomed chart; clicks there pan.
    pub overview: Option<Rect>,
    pub table: Rect,
    /// Table rows shown, and the scroll offset the table settled on.
    pub table_rows: usize,
    pub table_offset: usize,
    pub headers: Vec<(Rect, SortKey)>,
    pub buttons: Vec<(Rect, Action)>,
    pub log_height: Option<usize>,
    pub help_height: Option<usize>,
}

pub enum Overlay {
    Help {
        scroll: usize,
    },
    Log(Box<LogView>),
    /// Details of the selection, with the end of its log.
    Inspect {
        tail: Vec<String>,
    },
}

/// Typing a filter after `/`; the previous query returns on Esc.
pub struct Filtering {
    pub prompt: Prompt,
    previous: Query,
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

/// Run logs and what they say, filled in by a background reader.
#[derive(Default)]
pub struct Logs {
    pub index: Option<LogIndex>,
    pub facts: Facts,
    enricher: Option<Enricher>,
    /// Facts arrived that the analysis does not reflect yet.
    stale: bool,
}

impl Logs {
    fn start(dir: &Path, history: &History, known: &Facts) -> Self {
        let wanted: Vec<Timestamp> = history
            .rebuilds
            .iter()
            .rev()
            .map(|r| r.started)
            .filter(|t| known.get(*t).is_none())
            .collect();
        Self {
            index: None,
            facts: known.clone(),
            enricher: Some(Enricher::spawn(dir.to_owned(), wanted)),
            stale: false,
        }
    }

    pub fn scanning(&self) -> bool {
        self.enricher.as_ref().is_some_and(|e| !e.is_done())
    }

    pub fn get(&self, started: Timestamp) -> Option<&RunLog> {
        self.index.as_ref()?.get(started)
    }

    fn absorb(&mut self, updates: Vec<Update>) {
        for update in updates {
            match update {
                Update::Index(index) => self.index = Some(index),
                Update::Facts(batch) => {
                    self.stale = true;
                    for (started, facts) in batch {
                        self.facts.insert(started, facts);
                    }
                }
            }
        }
    }

    fn poll(&mut self) -> bool {
        let Some(enricher) = &mut self.enricher else {
            return false;
        };
        let updates = enricher.poll();
        let received = !updates.is_empty();
        let finished = enricher.is_done();
        self.absorb(updates);
        if finished {
            self.enricher = None;
        }
        received || finished
    }

    /// Blocks until every log has been read.
    pub fn wait(&mut self) {
        if let Some(enricher) = self.enricher.take() {
            let updates = enricher.wait();
            self.absorb(updates);
        }
    }
}

const DOUBLE_CLICK: Duration = Duration::from_millis(400);
const STATUS_TIME: Duration = Duration::from_secs(4);
/// Facts arriving in a stream re-run the analysis at most this often.
const REANALYSE_EVERY: Duration = Duration::from_millis(400);
const INSPECT_TAIL_LINES: usize = 12;

pub struct App {
    pub path: PathBuf,
    pub history: History,
    pub logs: Logs,
    pub filter: Filter,
    pub metric: Metric,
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
    /// Stack activation on build bars, or draw it as a second series.
    pub show_activation: bool,
    pub style: ChartStyle,
    pub viewport: Viewport,
    /// History index of the baseline the selection is compared with.
    pub pinned: Option<u32>,
    pub versus: Versus,
    comparison: OnceCell<Result<Comparison, String>>,
    pub overlay: Option<Overlay>,
    pub filtering: Option<Filtering>,
    pub hover: Option<Position>,
    /// Columns where a chart drag started and currently is.
    pub drag: Option<(u16, u16)>,
    /// A drag on the overview strip pans instead of zooming.
    panning: bool,
    last_click: Option<(Instant, usize)>,
    pub status: Option<Status>,
    pub hits: Hits,
    pub now: Timestamp,
    stamp: Option<FileStamp>,
    analysed: Instant,
}

impl App {
    pub fn new(path: PathBuf, history: History, filter: Filter) -> Self {
        let stamp = FileStamp::of(&path);
        let now = chrono::Utc::now().timestamp();
        let dir = path.parent().unwrap_or(Path::new(".")).to_owned();
        let logs = Logs::start(&dir, &history, &Facts::default());
        let analysis = Analysis::new(&history, &filter, &logs.facts, Smoother::default(), now);
        let mut app = Self {
            path,
            history,
            logs,
            filter,
            metric: Metric::Build,
            analysis,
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
            style: ChartStyle::Auto,
            viewport: Viewport::FULL,
            pinned: None,
            versus: Versus::default(),
            comparison: OnceCell::new(),
            overlay: None,
            filtering: None,
            hover: None,
            drag: None,
            panning: false,
            last_click: None,
            status: None,
            hits: Hits::default(),
            now,
            stamp,
            analysed: Instant::now(),
        };
        app.sort_rows();
        app.select_last_started();
        let diagnostics = &app.history.diagnostics;
        if diagnostics.malformed > 0 {
            let shown: Vec<String> = diagnostics
                .malformed_lines
                .iter()
                .map(u32::to_string)
                .collect();
            let text = format!(
                "Skipped {} (line {})",
                format::count(diagnostics.malformed, "malformed line"),
                shown.join(", ")
            );
            app.notify(Level::Error, text);
        }
        app
    }

    pub fn load(path: PathBuf, filter: Filter) -> io::Result<Self> {
        let history = History::load(&path)?;
        Ok(Self::new(path, history, filter))
    }

    /// Re-runs the analysis, keeping the selection on the same rebuild.
    fn reanalyse(&mut self, keep: Option<u32>) {
        let smoother = self.analysis.smoother();
        self.analysis = Analysis::new(
            &self.history,
            &self.filter,
            &self.logs.facts,
            smoother,
            self.now,
        );
        self.analysed = Instant::now();
        self.logs.stale = false;
        self.comparison = OnceCell::new();
        self.sort_rows();
        match keep.and_then(|index| self.analysis.position(index)) {
            Some(position) => self.cursor = self.rank[position] as usize,
            None => self.select_last_started(),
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
            key => {
                let metric = key.metric().unwrap_or_default();
                // Values are looked up once rather than in every comparison.
                let values: Vec<Option<f64>> = (0..rows.len() as u32)
                    .map(|p| metric.value(rebuild(&p)))
                    .collect();
                order.sort_by(|a, b| match (values[*a as usize], values[*b as usize]) {
                    (Some(x), Some(y)) => directed(x.total_cmp(&y)),
                    // Rebuilds without the value come last either way.
                    (x, y) => y.is_some().cmp(&x.is_some()),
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

    /// The chosen metric's view of the analysis.
    pub fn view(&self) -> &crate::analysis::MetricView {
        self.analysis.view(&self.history, self.metric)
    }

    pub fn smoothed(&self) -> &[Option<f64>] {
        self.analysis.smoothed(&self.history, self.metric)
    }

    pub fn smoother(&self) -> Smoother {
        self.analysis.smoother()
    }

    pub fn comparison(&self) -> &Result<Comparison, String> {
        self.comparison.get_or_init(|| {
            compare::compare(
                &self.history,
                &self.analysis,
                self.versus,
                self.pinned,
                self.now,
            )
        })
    }

    /// The pinned baseline's row position, when it is in view.
    pub fn pinned_position(&self) -> Option<usize> {
        self.pinned.and_then(|i| self.analysis.position(i))
    }

    pub fn notify(&mut self, level: Level, text: impl Into<String>) {
        self.status = Some(Status {
            text: text.into(),
            level,
            expires: Instant::now() + STATUS_TIME,
        });
    }

    /// Applies what the last frame laid out; returns whether that changes
    /// what the frame should have shown, as when a log first learns its height.
    pub fn absorb(&mut self, hits: Hits) -> bool {
        let mut stale = false;
        self.table_offset = hits.table_offset;
        match (&mut self.overlay, hits.log_height, hits.help_height) {
            (Some(Overlay::Log(log)), Some(height), _) => {
                let top = log.top;
                stale = log.height != height;
                log.set_height(height);
                stale |= log.top != top;
            }
            (Some(Overlay::Help { scroll }), _, Some(height)) => {
                *scroll = (*scroll).min(height);
            }
            _ => {}
        }
        self.hits = hits;
        stale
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
        self.viewport.window(low, high)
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

    /// The nearest row inside the zoom window, so a click never jumps off-screen.
    pub fn nearest_visible(&self, x: f64) -> Option<usize> {
        let visible = self.visible_positions();
        let nearest = self.nearest_position(x)?;
        Some(nearest.clamp(
            visible.start,
            visible.end.saturating_sub(1).max(visible.start),
        ))
    }

    fn fraction_of(&self, x: f64) -> f64 {
        let (low, high) = self.full_x_range();
        (x - low) / (high - low)
    }

    /// At least two rebuilds (or two hours) stay visible.
    fn minimum_zoom(&self) -> f64 {
        let (low, high) = self.full_x_range();
        let span = match self.x_axis {
            XAxis::Sequence => 2.0,
            XAxis::Time => 7200.0,
        };
        span / (high - low)
    }

    fn zoom_around(&mut self, anchor: f64, factor: f64) {
        let minimum = self.minimum_zoom();
        self.viewport.zoom_around(anchor, factor, minimum);
    }

    /// Pans the zoomed chart so the selection stays in view.
    fn reveal_selection(&mut self) {
        if let Some(position) = self.selected_position() {
            let at = self.fraction_of(self.x_of(position));
            self.viewport.reveal(at);
        }
    }

    // ── Input ────────────────────────────────────────────────────────────

    pub fn handle(&mut self, event: Event) -> Flow {
        match event {
            Event::Key(key) if key.kind != KeyEventKind::Release => self.handle_key(key),
            Event::Mouse(mouse) => self.handle_mouse(mouse),
            Event::Resize(..) | Event::FocusGained => Flow::Redraw,
            Event::Paste(text) => {
                if let Some(filtering) = &mut self.filtering {
                    for c in text.chars().filter(|c| !c.is_control()) {
                        filtering
                            .prompt
                            .handle(&KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE));
                    }
                    self.apply_query();
                    return Flow::Redraw;
                }
                Flow::Idle
            }
            _ => Flow::Idle,
        }
    }

    fn handle_key(&mut self, key: KeyEvent) -> Flow {
        if let Some(filtering) = &mut self.filtering {
            if key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL) {
                return Flow::Quit;
            }
            match filtering.prompt.handle(&key) {
                Edit::Changed => self.apply_query(),
                Edit::Accept => {
                    self.filtering = None;
                    if !self.filter.query.is_empty() {
                        let shown = format::count(self.analysis.rows.len(), "rebuild");
                        self.notify(Level::Info, format!("Filter: {shown} shown · Esc clears"));
                    }
                }
                Edit::Cancel => {
                    let previous = self
                        .filtering
                        .take()
                        .map(|f| f.previous)
                        .unwrap_or_default();
                    self.set_query(previous);
                }
                Edit::Moved | Edit::Ignored => {}
            }
            return Flow::Redraw;
        }
        if let Some(flow) = self.handle_overlay_key(&key) {
            return flow;
        }
        match keymap::action_for(&key) {
            Some(action) => self.apply(action),
            None => Flow::Idle,
        }
    }

    fn apply_query(&mut self) {
        if let Some(filtering) = &self.filtering {
            let query = Query::parse(&filtering.prompt.text);
            self.set_query(query);
        }
    }

    fn set_query(&mut self, query: Query) {
        if query != self.filter.query {
            let keep = self.selected_index();
            self.filter.query = query;
            self.viewport.reset();
            self.reanalyse(keep);
        }
    }

    fn handle_overlay_key(&mut self, key: &KeyEvent) -> Option<Flow> {
        let overlay = self.overlay.as_mut()?;
        let ctrl_c =
            key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL);
        match overlay {
            Overlay::Log(log) => match log.handle(key) {
                LogFlow::Stay => return Some(Flow::Redraw),
                LogFlow::Quit => return Some(Flow::Quit),
                LogFlow::Close => {}
            },
            Overlay::Help { scroll } => match key.code {
                _ if ctrl_c => return Some(Flow::Quit),
                KeyCode::Char('j') | KeyCode::Down => {
                    *scroll += 1;
                    return Some(Flow::Redraw);
                }
                KeyCode::Char('k') | KeyCode::Up => {
                    *scroll = scroll.saturating_sub(1);
                    return Some(Flow::Redraw);
                }
                _ => {}
            },
            Overlay::Inspect { .. } => match key.code {
                _ if ctrl_c => return Some(Flow::Quit),
                KeyCode::Enter => {
                    self.overlay = None;
                    self.open_log();
                    return Some(Flow::Redraw);
                }
                // Browse rebuilds without closing the details.
                KeyCode::Char('j' | 'k' | 'h' | 'l')
                | KeyCode::Up
                | KeyCode::Down
                | KeyCode::Left
                | KeyCode::Right => {
                    if let Some(action) = keymap::action_for(key) {
                        self.apply(action);
                        self.inspect();
                    }
                    return Some(Flow::Redraw);
                }
                _ => {}
            },
        }
        self.overlay = None;
        Some(Flow::Redraw)
    }

    pub fn apply(&mut self, action: Action) -> Flow {
        let keep = self.selected_index();
        match action {
            Action::Quit => return Flow::Quit,
            Action::Close if self.overlay.is_some() => self.overlay = None,
            Action::Close if self.viewport.is_zoomed() => self.viewport.reset(),
            Action::Close if !self.filter.query.is_empty() => {
                self.set_query(Query::default());
                self.notify(Level::Info, "Filter cleared");
            }
            Action::Close => return Flow::Quit,
            Action::Up(n) => self.move_cursor(-(n as isize)),
            Action::Down(n) => self.move_cursor(n as isize),
            Action::PageUp => self.move_cursor(-(self.page() as isize)),
            Action::PageDown => self.move_cursor(self.page() as isize),
            Action::First => self.move_cursor(isize::MIN / 2),
            Action::Last => self.move_cursor(isize::MAX / 2),
            Action::Previous => self.step_in_time(-1),
            Action::Next => self.step_in_time(1),
            Action::NextTab => self.tab = self.tab.step(1),
            Action::PreviousTab => self.tab = self.tab.step(-1),
            Action::ShowTab(tab) => self.tab = tab,
            Action::CycleMetric => {
                // Metric views are cached, so this needs no new analysis.
                self.metric = self.metric.next();
            }
            Action::CycleTool => {
                let tools = self.history.tools.len();
                self.filter.tool = match self.filter.tool {
                    None => Some(ToolId(0)),
                    Some(ToolId(i)) if usize::from(i) + 1 < tools => Some(ToolId(i + 1)),
                    Some(_) => None,
                };
                self.viewport.reset();
                self.reanalyse(keep);
            }
            Action::CyclePeriod => {
                self.filter.period = self.filter.period.next();
                self.viewport.reset();
                self.reanalyse(keep);
            }
            Action::ToggleFailed => {
                self.filter.include_failed = !self.filter.include_failed;
                self.reanalyse(keep);
            }
            Action::CycleSort => self.sort_by(self.sort.next(), None),
            Action::ReverseSort => self.sort_by(self.sort, Some(!self.descending)),
            Action::SortBy(key) => {
                let descending = if key == self.sort {
                    !self.descending
                } else {
                    key.natural_descending()
                };
                self.sort_by(key, Some(descending));
            }
            Action::ToggleTimeAxis => {
                self.x_axis = match self.x_axis {
                    XAxis::Sequence => XAxis::Time,
                    XAxis::Time => XAxis::Sequence,
                };
                self.viewport.reset();
            }
            Action::ToggleLogScale => self.log_scale = !self.log_scale,
            Action::ToggleActivation => self.show_activation = !self.show_activation,
            Action::CycleChart => {
                self.style = self.style.next();
                self.notify(Level::Info, format!("Chart: {}", self.style.label()));
            }
            Action::NextSmoother | Action::PreviousSmoother => {
                let smoother = if action == Action::NextSmoother {
                    self.smoother().next()
                } else {
                    self.smoother().previous()
                };
                self.analysis.set_smoother(smoother);
                if smoother == Smoother::Levels && self.view().levels.len() < 2 {
                    self.notify(Level::Info, "Levels: no lasting shift in this view");
                }
            }
            Action::ZoomIn | Action::ZoomOut => {
                let anchor = self
                    .selected_position()
                    .map_or(0.5, |p| self.fraction_of(self.x_of(p)));
                let factor = if action == Action::ZoomIn { 0.5 } else { 2.0 };
                self.zoom_around(anchor, factor);
            }
            Action::ResetZoom => self.viewport.reset(),
            Action::PanLeft => self.viewport.pan(-0.25),
            Action::PanRight => self.viewport.pan(0.25),
            Action::TogglePin => self.toggle_pin(keep),
            Action::NextOutlier => self.jump_to_outlier(1),
            Action::PreviousOutlier => self.jump_to_outlier(-1),
            Action::NextFailure => self.jump_to_failure(1),
            Action::PreviousFailure => self.jump_to_failure(-1),
            Action::OpenLog => self.open_log(),
            Action::Inspect => self.inspect(),
            Action::Filter => {
                self.filtering = Some(Filtering {
                    prompt: Prompt::new(self.filter.query.text()),
                    previous: self.filter.query.clone(),
                });
            }
            Action::CycleVersus => {
                self.versus = self.versus.next();
                self.comparison = OnceCell::new();
                self.tab = Tab::Compare;
            }
            Action::Help => self.overlay = Some(Overlay::Help { scroll: 0 }),
            Action::Reload => self.reload(true),
        }
        Flow::Redraw
    }

    fn sort_by(&mut self, key: SortKey, descending: Option<bool>) {
        let keep = self.selected_index();
        self.sort = key;
        self.descending = descending.unwrap_or_else(|| key.natural_descending());
        self.sort_rows();
        if let Some(position) = keep.and_then(|i| self.analysis.position(i)) {
            self.cursor = self.rank[position] as usize;
        }
    }

    fn toggle_pin(&mut self, keep: Option<u32>) {
        self.pinned = if self.pinned == keep { None } else { keep };
        self.comparison = OnceCell::new();
        match self.pinned.map(|i| &self.history.rebuilds[i as usize]) {
            Some(rebuild) => {
                let when = format::time(rebuild.started, "%a %d %b %H:%M");
                self.notify(Level::Info, format!("Baseline: rebuild of {when}"));
            }
            None => self.notify(Level::Info, "Baseline cleared"),
        }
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

    /// The next row position after the selection (wrapping) that matches.
    fn find_from_selection(
        &self,
        direction: isize,
        matches: impl Fn(usize) -> bool,
    ) -> Option<usize> {
        let start = self.selected_position()?;
        let n = self.analysis.rows.len() as isize;
        (1..=n)
            .map(|step| (start as isize + direction * step).rem_euclid(n) as usize)
            .find(|&p| matches(p))
    }

    fn jump_to_outlier(&mut self, direction: isize) {
        let outliers = &self.view().outliers;
        let found = self.find_from_selection(direction, |p| outliers[p].is_some());
        match found {
            Some(position) => {
                let kind = match outliers[position].map(|o| o.direction) {
                    Some(Direction::Fast) => "unusually fast",
                    _ => "unusually slow",
                };
                let text = format!("Outlier: {kind} {}", self.metric.label());
                self.select_position(position);
                self.notify(Level::Info, text);
            }
            None => self.notify(
                Level::Info,
                format!("No {} outliers in this view", self.metric.label()),
            ),
        }
    }

    fn jump_to_failure(&mut self, direction: isize) {
        if !self.filter.include_failed {
            if self.analysis.counts.failures() == 0 {
                return self.notify(Level::Info, "No failed rebuilds in this view");
            }
            let keep = self.selected_index();
            self.filter.include_failed = true;
            self.reanalyse(keep);
        }
        let found = self.find_from_selection(direction, |p| !self.rebuild_at(p).succeeded());
        match found {
            Some(position) => {
                self.select_position(position);
                let rebuild = self.rebuild_at(position);
                let reason = self
                    .logs
                    .facts
                    .get(rebuild.started)
                    .and_then(|f| f.error.as_deref())
                    .map_or_else(
                        || format!("{} (exit {})", rebuild.outcome().label(), rebuild.exit),
                        str::to_owned,
                    );
                self.notify(Level::Error, reason);
            }
            None => self.notify(Level::Info, "No failed rebuilds in this view"),
        }
    }

    fn open_log(&mut self) {
        let Some(rebuild) = self.selected().cloned() else {
            return;
        };
        if self.logs.index.is_none() {
            return self.notify(Level::Info, "Still indexing logs…");
        }
        let Some(path) = self.logs.get(rebuild.started).map(|log| log.path.clone()) else {
            let tool = self.tool_name(rebuild.tool).to_owned();
            return self.notify(
                Level::Info,
                format!("No log for this rebuild ({tool} runs keep no log here)"),
            );
        };
        match LogView::open(&path) {
            Ok(view) => self.overlay = Some(Overlay::Log(Box::new(view))),
            Err(error) => self.notify(Level::Error, format!("{}: {error}", path.display())),
        }
    }

    fn inspect(&mut self) {
        let Some(started) = self.selected().map(|r| r.started) else {
            return;
        };
        let tail = self
            .logs
            .get(started)
            .and_then(|log| logs::tail(&log.path, INSPECT_TAIL_LINES).ok())
            .unwrap_or_default();
        self.overlay = Some(Overlay::Inspect { tail });
    }

    fn handle_mouse(&mut self, mouse: MouseEvent) -> Flow {
        let at = Position::new(mouse.column, mouse.row);
        match &mut self.overlay {
            Some(Overlay::Log(log)) => {
                match mouse.kind {
                    MouseEventKind::ScrollDown => log.scroll_by(3),
                    MouseEventKind::ScrollUp => log.scroll_by(-3),
                    _ => return Flow::Idle,
                }
                return Flow::Redraw;
            }
            Some(Overlay::Help { scroll }) => {
                match mouse.kind {
                    MouseEventKind::ScrollDown => *scroll += 2,
                    MouseEventKind::ScrollUp => *scroll = scroll.saturating_sub(2),
                    MouseEventKind::Down(_) => self.overlay = None,
                    _ => return Flow::Idle,
                }
                return Flow::Redraw;
            }
            Some(Overlay::Inspect { .. }) => {
                if matches!(mouse.kind, MouseEventKind::Down(_)) {
                    self.overlay = None;
                    return Flow::Redraw;
                }
                return Flow::Idle;
            }
            None => {}
        }
        let plot = self.hits.plot.filter(|p| p.area.contains(at));
        let overview = self.hits.overview.filter(|r| r.contains(at));
        let in_table = self.hits.table.contains(at);
        let shift = mouse.modifiers.contains(KeyModifiers::SHIFT);
        match mouse.kind {
            MouseEventKind::Moved => {
                let hover = plot.map(|_| at);
                if hover == self.hover {
                    return Flow::Idle;
                }
                self.hover = hover;
            }
            MouseEventKind::ScrollLeft | MouseEventKind::ScrollRight if plot.is_some() => {
                let by = if mouse.kind == MouseEventKind::ScrollLeft {
                    -0.1
                } else {
                    0.1
                };
                self.viewport.pan(by);
            }
            MouseEventKind::ScrollDown | MouseEventKind::ScrollUp => {
                let down = mouse.kind == MouseEventKind::ScrollDown;
                match plot {
                    Some(_) if shift => self.viewport.pan(if down { 0.1 } else { -0.1 }),
                    Some(plot) => {
                        let anchor = self.fraction_of(plot.x_at(at.x));
                        self.zoom_around(anchor, if down { 2.0 } else { 0.5 });
                    }
                    None => self.move_cursor(if down { 1 } else { -1 }),
                }
            }
            MouseEventKind::Down(MouseButton::Left) => {
                if let Some(&(_, action)) = self.hits.buttons.iter().find(|(r, _)| r.contains(at)) {
                    return self.apply(action);
                }
                if let Some(&(_, key)) = self.hits.headers.iter().find(|(r, _)| r.contains(at)) {
                    return self.apply(Action::SortBy(key));
                }
                if let Some(strip) = overview {
                    self.pan_overview(strip, at.x);
                    self.panning = true;
                } else if plot.is_some() {
                    self.drag = Some((at.x, at.x));
                } else if in_table {
                    self.click_row(at.y);
                } else {
                    return Flow::Idle;
                }
            }
            MouseEventKind::Down(MouseButton::Right) => {
                let position = match (plot, in_table) {
                    (Some(plot), _) => self.nearest_visible(plot.x_at(at.x)),
                    (None, true) => self.row_at(at.y).map(|index| self.order[index] as usize),
                    _ => None,
                };
                let Some(position) = position else {
                    return Flow::Idle;
                };
                self.select_position(position);
                let keep = self.selected_index();
                self.toggle_pin(keep);
            }
            MouseEventKind::Drag(MouseButton::Left) => {
                if self.panning {
                    if let Some(strip) = self.hits.overview {
                        self.pan_overview(strip, at.x);
                    }
                    return Flow::Redraw;
                }
                let (Some((start, _)), Some(plot)) = (self.drag, self.hits.plot) else {
                    return Flow::Idle;
                };
                let right = plot.area.right().saturating_sub(1);
                self.drag = Some((start, at.x.clamp(plot.area.x, right)));
            }
            MouseEventKind::Up(MouseButton::Left) => {
                if std::mem::take(&mut self.panning) {
                    return Flow::Redraw;
                }
                let (Some((start, end)), Some(plot)) = (self.drag.take(), self.hits.plot) else {
                    return Flow::Idle;
                };
                if start.abs_diff(end) >= 2 {
                    let a = self.fraction_of(plot.x_at(start));
                    let b = self.fraction_of(plot.x_at(end));
                    let minimum = self.minimum_zoom();
                    self.viewport.select(a, b, minimum);
                } else if let Some(position) = self.nearest_visible(plot.x_at(end)) {
                    self.select_position(position);
                }
            }
            _ => return Flow::Idle,
        }
        Flow::Redraw
    }

    /// Centres the zoom window where the overview strip was clicked.
    fn pan_overview(&mut self, strip: Rect, column: u16) {
        let at = f64::from(column.saturating_sub(strip.x)) + 0.5;
        self.viewport.center_on(at / f64::from(strip.width.max(1)));
    }

    fn row_at(&self, y: u16) -> Option<usize> {
        let row = usize::from(y.checked_sub(self.hits.table.y)?);
        let index = self.table_offset + row;
        (row < self.hits.table_rows && index < self.order.len()).then_some(index)
    }

    fn click_row(&mut self, y: u16) {
        let Some(index) = self.row_at(y) else {
            return;
        };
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

    /// Whether background work is under way that the event loop should
    /// check on soon.
    pub fn busy(&self) -> bool {
        self.logs.scanning() || self.logs.stale
    }

    /// Takes in log facts, expires the status line and reloads a changed
    /// history file.
    pub fn tick(&mut self) -> Flow {
        let mut flow = Flow::Idle;
        if self.logs.poll() {
            flow = Flow::Redraw;
        }
        if self.logs.stale && (!self.logs.scanning() || self.analysed.elapsed() >= REANALYSE_EVERY)
        {
            self.logs.facts.derive(&self.history);
            let keep = self.selected_index();
            self.reanalyse(keep);
            flow = Flow::Redraw;
        }
        if self
            .status
            .as_ref()
            .is_some_and(|s| Instant::now() >= s.expires)
        {
            self.status = None;
            flow = Flow::Redraw;
        }
        flow
    }

    /// Checks the history file for appended records.
    pub fn watch(&mut self) -> Flow {
        let stamp = FileStamp::of(&self.path);
        if stamp.is_some() && stamp != self.stamp {
            self.reload(false);
            return Flow::Redraw;
        }
        Flow::Idle
    }

    /// Blocks until all logs are read and reflected; for tests and reports.
    pub fn wait_for_logs(&mut self) {
        self.logs.wait();
        self.logs.facts.derive(&self.history);
        let keep = self.selected_index();
        self.reanalyse(keep);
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
        let key = |history: &History, index: u32| {
            let r = &history.rebuilds[index as usize];
            (r.started, r.line)
        };
        let selected = self.selected_index().map(|i| key(&self.history, i));
        let pinned = self.pinned.map(|i| key(&self.history, i));
        let added = history
            .rebuilds
            .len()
            .saturating_sub(self.history.rebuilds.len());
        self.history = history;
        let keep = selected
            .filter(|_| !following_latest)
            .and_then(|(started, line)| self.history.find(started, line));
        self.pinned = pinned.and_then(|(started, line)| self.history.find(started, line));
        let dir = self.path.parent().unwrap_or(Path::new(".")).to_owned();
        let known = std::mem::take(&mut self.logs.facts);
        self.logs = Logs::start(&dir, &self.history, &known);
        self.logs.facts.derive(&self.history);
        self.now = chrono::Utc::now().timestamp();
        self.reanalyse(keep);
        if requested || added > 0 {
            let text = match added {
                0 => "Reloaded".to_owned(),
                n => format!("Reloaded: {} new", format::count(n, "rebuild")),
            };
            self.notify(Level::Info, text);
        }
    }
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
mod tests;

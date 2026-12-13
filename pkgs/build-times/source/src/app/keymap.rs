//! Every key binding in one table, which drives input handling, the help
//! overlay and the footer hints alike, so they cannot drift apart.

use super::{Action, Tab};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Char(char),
    Ctrl(char),
    Code(KeyCode),
}

impl Key {
    pub fn matches(self, event: &KeyEvent) -> bool {
        let ctrl = event.modifiers.contains(KeyModifiers::CONTROL);
        match self {
            Self::Char(c) => !ctrl && event.code == KeyCode::Char(c),
            Self::Ctrl(c) => ctrl && event.code == KeyCode::Char(c),
            Self::Code(code) => event.code == code,
        }
    }

    pub fn label(self) -> String {
        match self {
            Self::Char(' ') => "Space".into(),
            Self::Char(c) => c.to_string(),
            Self::Ctrl(c) => format!("Ctrl-{}", c.to_ascii_uppercase()),
            Self::Code(code) => match code {
                KeyCode::Up => "↑".into(),
                KeyCode::Down => "↓".into(),
                KeyCode::Left => "←".into(),
                KeyCode::Right => "→".into(),
                KeyCode::PageUp => "PgUp".into(),
                KeyCode::PageDown => "PgDn".into(),
                KeyCode::Home => "Home".into(),
                KeyCode::End => "End".into(),
                KeyCode::Enter => "⏎".into(),
                KeyCode::Esc => "Esc".into(),
                KeyCode::Tab => "Tab".into(),
                KeyCode::BackTab => "S-Tab".into(),
                other => format!("{other}"),
            },
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Group {
    Navigate,
    Chart,
    Data,
    Inspect,
    General,
}

impl Group {
    pub const ALL: [Self; 5] = [
        Self::Navigate,
        Self::Chart,
        Self::Data,
        Self::Inspect,
        Self::General,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Navigate => "Navigate",
            Self::Chart => "Chart",
            Self::Data => "Filter and data",
            Self::Inspect => "Inspect and compare",
            Self::General => "General",
        }
    }
}

pub struct Binding {
    pub keys: &'static [Key],
    pub action: Action,
    pub group: Group,
    pub text: &'static str,
}

impl Binding {
    pub fn keys_label(&self) -> String {
        self.keys
            .iter()
            .map(|k| k.label())
            .collect::<Vec<_>>()
            .join(" ")
    }
}

use Key::{Char, Code, Ctrl};

const fn bind(keys: &'static [Key], action: Action, group: Group, text: &'static str) -> Binding {
    Binding {
        keys,
        action,
        group,
        text,
    }
}

pub const BINDINGS: &[Binding] = &[
    bind(
        &[Char('j'), Code(KeyCode::Down)],
        Action::Down(1),
        Group::Navigate,
        "next row",
    ),
    bind(
        &[Char('k'), Code(KeyCode::Up)],
        Action::Up(1),
        Group::Navigate,
        "previous row",
    ),
    bind(
        &[Char('h'), Code(KeyCode::Left)],
        Action::Previous,
        Group::Navigate,
        "earlier rebuild, whatever the sort",
    ),
    bind(
        &[Char('l'), Code(KeyCode::Right)],
        Action::Next,
        Group::Navigate,
        "later rebuild",
    ),
    bind(
        &[Char('J'), Code(KeyCode::PageDown), Ctrl('d')],
        Action::PageDown,
        Group::Navigate,
        "page down",
    ),
    bind(
        &[Char('K'), Code(KeyCode::PageUp), Ctrl('u')],
        Action::PageUp,
        Group::Navigate,
        "page up",
    ),
    bind(
        &[Char('g'), Code(KeyCode::Home)],
        Action::First,
        Group::Navigate,
        "first row",
    ),
    bind(
        &[Char('G'), Code(KeyCode::End)],
        Action::Last,
        Group::Navigate,
        "last row",
    ),
    bind(
        &[Char('o')],
        Action::NextOutlier,
        Group::Navigate,
        "next outlier",
    ),
    bind(
        &[Char('O')],
        Action::PreviousOutlier,
        Group::Navigate,
        "previous outlier",
    ),
    bind(
        &[Char('e')],
        Action::NextFailure,
        Group::Navigate,
        "next failed rebuild",
    ),
    bind(
        &[Char('E')],
        Action::PreviousFailure,
        Group::Navigate,
        "previous failed rebuild",
    ),
    bind(
        &[Char('1')],
        Action::ShowTab(Tab::Timeline),
        Group::Navigate,
        "timeline",
    ),
    bind(
        &[Char('2')],
        Action::ShowTab(Tab::Statistics),
        Group::Navigate,
        "statistics",
    ),
    bind(
        &[Char('3')],
        Action::ShowTab(Tab::Compare),
        Group::Navigate,
        "compare",
    ),
    bind(
        &[Code(KeyCode::Tab)],
        Action::NextTab,
        Group::Navigate,
        "next tab",
    ),
    bind(
        &[Code(KeyCode::BackTab)],
        Action::PreviousTab,
        Group::Navigate,
        "previous tab",
    ),
    bind(
        &[Char('c')],
        Action::CycleChart,
        Group::Chart,
        "style: auto, bars, lines, dots",
    ),
    bind(
        &[Char('+'), Char('=')],
        Action::ZoomIn,
        Group::Chart,
        "zoom in around the selection",
    ),
    bind(
        &[Char('-'), Char('_')],
        Action::ZoomOut,
        Group::Chart,
        "zoom out",
    ),
    bind(&[Char('[')], Action::PanLeft, Group::Chart, "pan earlier"),
    bind(&[Char(']')], Action::PanRight, Group::Chart, "pan later"),
    bind(&[Char('0')], Action::ResetZoom, Group::Chart, "reset zoom"),
    bind(
        &[Char('t')],
        Action::ToggleTimeAxis,
        Group::Chart,
        "x axis: rebuild order or time",
    ),
    bind(
        &[Char('y')],
        Action::ToggleLogScale,
        Group::Chart,
        "y axis: linear or log",
    ),
    bind(
        &[Char('a')],
        Action::ToggleActivation,
        Group::Chart,
        "stack or overlay activation",
    ),
    bind(
        &[Char('w')],
        Action::NextSmoother,
        Group::Chart,
        "trend line: median, mean, levels",
    ),
    bind(
        &[Char('W')],
        Action::PreviousSmoother,
        Group::Chart,
        "previous trend line",
    ),
    bind(
        &[Char('/')],
        Action::Filter,
        Group::Data,
        "filter: words, !word, >5m, <30s",
    ),
    bind(
        &[Char('m')],
        Action::CycleMetric,
        Group::Data,
        "metric: build, activation, total",
    ),
    bind(
        &[Char('f')],
        Action::CycleTool,
        Group::Data,
        "tool: all, pinned, nh",
    ),
    bind(
        &[Char('p')],
        Action::CyclePeriod,
        Group::Data,
        "period: all, 7d, 30d, 90d, 365d",
    ),
    bind(
        &[Char('x')],
        Action::ToggleFailed,
        Group::Data,
        "show failed rebuilds",
    ),
    bind(
        &[Char('s')],
        Action::CycleSort,
        Group::Data,
        "sort by the next column",
    ),
    bind(
        &[Char('S')],
        Action::ReverseSort,
        Group::Data,
        "reverse the sort",
    ),
    bind(
        &[Code(KeyCode::Enter)],
        Action::OpenLog,
        Group::Inspect,
        "view the rebuild's log",
    ),
    bind(
        &[Char('i'), Char(' ')],
        Action::Inspect,
        Group::Inspect,
        "rebuild details",
    ),
    bind(
        &[Char('b')],
        Action::TogglePin,
        Group::Inspect,
        "pin as baseline to compare with",
    ),
    bind(
        &[Char('v')],
        Action::CycleVersus,
        Group::Inspect,
        "comparison: split, 7d, 30d, tools",
    ),
    bind(
        &[Char('r')],
        Action::Reload,
        Group::General,
        "reload (also automatic)",
    ),
    bind(&[Char('?')], Action::Help, Group::General, "this help"),
    bind(
        &[Code(KeyCode::Esc)],
        Action::Close,
        Group::General,
        "close, unzoom, clear filter, quit",
    ),
    bind(
        &[Char('q'), Ctrl('c')],
        Action::Quit,
        Group::General,
        "quit",
    ),
];

pub fn action_for(key: &KeyEvent) -> Option<Action> {
    BINDINGS
        .iter()
        .find(|b| b.keys.iter().any(|k| k.matches(key)))
        .map(|b| b.action)
}

/// The first key bound to `action`, for hints.
pub fn key_for(action: Action) -> Option<Key> {
    BINDINGS
        .iter()
        .find(|b| b.action == action)
        .and_then(|b| b.keys.first().copied())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_key_is_bound_twice() {
        let keys: Vec<Key> = BINDINGS
            .iter()
            .flat_map(|b| b.keys.iter().copied())
            .collect();
        for (i, key) in keys.iter().enumerate() {
            assert!(!keys[i + 1..].contains(key), "{key:?} is bound twice");
        }
    }

    #[test]
    fn every_binding_resolves_to_its_action() {
        for binding in BINDINGS {
            for key in binding.keys {
                let event = match *key {
                    Key::Char(c) => KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE),
                    Key::Ctrl(c) => KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL),
                    Key::Code(code) => KeyEvent::new(code, KeyModifiers::NONE),
                };
                assert_eq!(action_for(&event), Some(binding.action), "{key:?}");
            }
            assert!(!binding.text.is_empty());
        }
        assert_eq!(key_for(Action::Help), Some(Key::Char('?')));
        assert_eq!(Key::Ctrl('d').label(), "Ctrl-D");
        assert_eq!(Key::Char(' ').label(), "Space");
    }

    #[test]
    fn shifted_letters_and_control_do_not_collide() {
        let shifted = KeyEvent::new(KeyCode::Char('J'), KeyModifiers::SHIFT);
        assert_eq!(action_for(&shifted), Some(Action::PageDown));
        let ctrl_j = KeyEvent::new(KeyCode::Char('j'), KeyModifiers::CONTROL);
        assert_eq!(action_for(&ctrl_j), None);
    }
}

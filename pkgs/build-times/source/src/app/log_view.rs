//! A scrollable, searchable view of one run log.

use super::prompt::{Edit, Prompt};
use crate::logs::strip_terminal_codes;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use std::{
    fs,
    io::{self, Read, Seek, SeekFrom},
    path::{Path, PathBuf},
};

/// Logs are read from their end; a whole Nix build log is rarely needed.
const TAIL_BYTES: u64 = 4 << 20;
const HORIZONTAL_STEP: usize = 16;

pub struct LogView {
    pub path: PathBuf,
    pub lines: Vec<String>,
    pub truncated: bool,
    /// First line shown.
    pub top: usize,
    /// Lines visible in the last frame.
    pub height: usize,
    /// Columns scrolled past when lines are not wrapped.
    pub left: usize,
    pub wrap: bool,
    /// Lines that look like errors, for `e`.
    pub errors: Vec<usize>,
    pub search: Option<Search>,
    /// The search being typed after `/`.
    pub prompt: Option<Prompt>,
}

pub struct Search {
    pub query: String,
    pub matches: Vec<usize>,
    pub current: Option<usize>,
}

/// What a key did to the log view.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LogFlow {
    Stay,
    Close,
    Quit,
}

pub fn is_error(line: &str) -> bool {
    let lower = line.trim_start().to_ascii_lowercase();
    lower.starts_with("error")
        || lower.contains(" failed")
        || lower.starts_with("fatal:")
        || lower.contains("error:")
}

impl LogView {
    pub fn open(path: &Path) -> io::Result<Self> {
        let mut file = fs::File::open(path)?;
        let length = file.metadata()?.len();
        let truncated = length > TAIL_BYTES;
        if truncated {
            file.seek(SeekFrom::Start(length - TAIL_BYTES))?;
        }
        let mut bytes = Vec::with_capacity(length.min(TAIL_BYTES) as usize);
        file.read_to_end(&mut bytes)?;
        Ok(Self::from_text(
            path,
            &String::from_utf8_lossy(&bytes),
            truncated,
        ))
    }

    pub fn from_text(path: &Path, text: &str, truncated: bool) -> Self {
        let mut lines: Vec<String> = text.lines().map(strip_terminal_codes).collect();
        if truncated && !lines.is_empty() {
            // The first line starts mid-way.
            lines.remove(0);
        }
        let errors = lines
            .iter()
            .enumerate()
            .filter(|(_, line)| is_error(line))
            .map(|(i, _)| i)
            .collect();
        let mut view = Self {
            path: path.to_owned(),
            lines,
            truncated,
            top: 0,
            height: 1,
            left: 0,
            wrap: false,
            errors,
            search: None,
            prompt: None,
        };
        view.top = view.max_top();
        view
    }

    pub fn max_top(&self) -> usize {
        self.lines.len().saturating_sub(self.height.max(1))
    }

    /// Keeps the position valid after the visible height changed.
    pub fn set_height(&mut self, height: usize) {
        let following = self.top >= self.max_top();
        self.height = height.max(1);
        if following {
            self.top = self.max_top();
        }
        self.top = self.top.min(self.max_top());
    }

    pub fn scroll_by(&mut self, delta: isize) {
        self.top = self.top.saturating_add_signed(delta).min(self.max_top());
    }

    fn show(&mut self, line: usize) {
        if line < self.top || line >= self.top + self.height {
            self.top = line.saturating_sub(self.height / 3).min(self.max_top());
        }
    }

    pub fn find(&mut self, query: &str) {
        let needle = query.to_lowercase();
        if needle.is_empty() {
            self.search = None;
            return;
        }
        let matches: Vec<usize> = self
            .lines
            .iter()
            .enumerate()
            .filter(|(_, line)| line.to_lowercase().contains(&needle))
            .map(|(i, _)| i)
            .collect();
        self.search = Some(Search {
            query: query.to_owned(),
            matches,
            current: None,
        });
        self.next_match(1);
    }

    /// Moves to the next (or previous) match after the top line.
    pub fn next_match(&mut self, direction: isize) {
        let Some(search) = &mut self.search else {
            return;
        };
        let found = step(
            &search.matches,
            search.current.map_or(self.top, |c| search.matches[c]),
            direction,
        );
        search.current = found.map(|line| search.matches.partition_point(|m| *m < line));
        if let Some(line) = found {
            self.show(line);
        }
    }

    pub fn next_error(&mut self, direction: isize) {
        let from = self.top + self.height / 3;
        if let Some(line) = step(&self.errors, from, direction) {
            self.show(line);
        }
    }

    pub fn handle(&mut self, key: &KeyEvent) -> LogFlow {
        if let Some(prompt) = &mut self.prompt {
            match prompt.handle(key) {
                Edit::Accept => {
                    let query = prompt.text.clone();
                    self.prompt = None;
                    self.find(&query);
                }
                Edit::Cancel => self.prompt = None,
                _ => {}
            }
            return LogFlow::Stay;
        }
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let page = self.height.max(2) as isize - 1;
        match key.code {
            KeyCode::Char('c') if ctrl => return LogFlow::Quit,
            KeyCode::Char('d') if ctrl => self.scroll_by(page / 2),
            KeyCode::Char('u') if ctrl => self.scroll_by(-page / 2),
            KeyCode::Char('j') | KeyCode::Down => self.scroll_by(1),
            KeyCode::Char('k') | KeyCode::Up => self.scroll_by(-1),
            KeyCode::PageDown | KeyCode::Char(' ') => self.scroll_by(page),
            KeyCode::PageUp => self.scroll_by(-page),
            KeyCode::Char('g') | KeyCode::Home => self.top = 0,
            KeyCode::Char('G') | KeyCode::End => self.top = self.max_top(),
            KeyCode::Char('h') | KeyCode::Left => {
                self.left = self.left.saturating_sub(HORIZONTAL_STEP)
            }
            KeyCode::Char('l') | KeyCode::Right if !self.wrap => self.left += HORIZONTAL_STEP,
            KeyCode::Char('w') => {
                self.wrap = !self.wrap;
                self.left = 0;
            }
            KeyCode::Char('/') => self.prompt = Some(Prompt::default()),
            KeyCode::Char('n') => self.next_match(1),
            KeyCode::Char('N') => self.next_match(-1),
            KeyCode::Char('e') => self.next_error(1),
            KeyCode::Char('E') => self.next_error(-1),
            KeyCode::Esc if self.search.is_some() => self.search = None,
            KeyCode::Esc | KeyCode::Char('q') | KeyCode::Enter => return LogFlow::Close,
            _ => {}
        }
        LogFlow::Stay
    }
}

/// The first item after (or before) `from` in sorted `items`, wrapping.
fn step(items: &[usize], from: usize, direction: isize) -> Option<usize> {
    if items.is_empty() {
        return None;
    }
    if direction >= 0 {
        let index = items.partition_point(|i| *i <= from);
        Some(items[index % items.len()])
    } else {
        let index = items.partition_point(|i| *i < from);
        Some(items[(index + items.len() - 1) % items.len()])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press(view: &mut LogView, code: KeyCode) -> LogFlow {
        view.handle(&KeyEvent::new(code, KeyModifiers::NONE))
    }

    fn sample() -> LogView {
        let mut text = String::new();
        for i in 0..100 {
            match i {
                20 => text += "error: builder for '/nix/store/x.drv' failed\n",
                70 => text += "\u{1b}[31merror:\u{1b}[0m second\n",
                _ => text += &format!("building line {i}\n"),
            }
        }
        let mut view = LogView::from_text(Path::new("/x.log"), &text, false);
        view.set_height(10);
        view
    }

    #[test]
    fn opens_at_the_end_and_scrolls() {
        let mut view = sample();
        assert_eq!(view.top, 90);
        press(&mut view, KeyCode::Char('k'));
        assert_eq!(view.top, 89);
        press(&mut view, KeyCode::Char('g'));
        assert_eq!(view.top, 0);
        press(&mut view, KeyCode::PageDown);
        assert_eq!(view.top, 9);
        press(&mut view, KeyCode::End);
        assert_eq!(view.top, 90);
        view.set_height(20);
        assert_eq!(view.top, 80);
        assert_eq!(press(&mut view, KeyCode::Char('q')), LogFlow::Close);
    }

    #[test]
    fn jumps_between_errors_and_matches() {
        let mut view = sample();
        assert_eq!(view.errors, [20, 70]);
        press(&mut view, KeyCode::Char('g'));
        press(&mut view, KeyCode::Char('e'));
        assert!(view.top <= 20 && 20 < view.top + view.height);
        press(&mut view, KeyCode::Char('e'));
        assert!(view.top <= 70 && 70 < view.top + view.height);
        press(&mut view, KeyCode::Char('/'));
        for c in "LINE 4".chars() {
            press(&mut view, KeyCode::Char(c));
        }
        press(&mut view, KeyCode::Enter);
        let search = view.search.as_ref().unwrap();
        assert_eq!(search.matches.len(), 11);
        let first = search.matches[search.current.unwrap()];
        press(&mut view, KeyCode::Char('n'));
        let second = {
            let s = view.search.as_ref().unwrap();
            s.matches[s.current.unwrap()]
        };
        assert!(second > first || second == 4);
        press(&mut view, KeyCode::Esc);
        assert!(view.search.is_none());
        assert_eq!(press(&mut view, KeyCode::Esc), LogFlow::Close);
    }

    #[test]
    fn steps_wrap_around() {
        assert_eq!(step(&[3, 8], 8, 1), Some(3));
        assert_eq!(step(&[3, 8], 3, -1), Some(8));
        assert_eq!(step(&[3, 8], 5, 1), Some(8));
        assert_eq!(step(&[], 5, 1), None);
    }
}

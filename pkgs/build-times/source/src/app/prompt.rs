//! A one-line text input with the usual readline keys.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Prompt {
    pub text: String,
    /// Byte offset of the cursor, always on a character boundary.
    pub cursor: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edit {
    /// The text changed.
    Changed,
    /// Only the cursor moved, or nothing happened.
    Moved,
    Accept,
    Cancel,
    Ignored,
}

impl Prompt {
    pub fn new(text: &str) -> Self {
        Self {
            text: text.to_owned(),
            cursor: text.len(),
        }
    }

    fn previous_boundary(&self) -> usize {
        self.text[..self.cursor]
            .char_indices()
            .next_back()
            .map_or(0, |(i, _)| i)
    }

    fn next_boundary(&self) -> usize {
        self.text[self.cursor..]
            .chars()
            .next()
            .map_or(self.cursor, |c| self.cursor + c.len_utf8())
    }

    /// Start of the word before the cursor, skipping spaces first.
    fn word_start(&self) -> usize {
        let before = &self.text[..self.cursor];
        let trimmed = before.trim_end();
        trimmed.rfind(char::is_whitespace).map_or(0, |i| {
            i + trimmed[i..].chars().next().map_or(1, char::len_utf8)
        })
    }

    pub fn handle(&mut self, key: &KeyEvent) -> Edit {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        match key.code {
            KeyCode::Enter => Edit::Accept,
            KeyCode::Esc => Edit::Cancel,
            KeyCode::Char('c' | 'g') if ctrl => Edit::Cancel,
            KeyCode::Char('u') if ctrl => {
                self.text.replace_range(..self.cursor, "");
                self.cursor = 0;
                Edit::Changed
            }
            KeyCode::Char('w') if ctrl => {
                let start = self.word_start();
                self.text.replace_range(start..self.cursor, "");
                self.cursor = start;
                Edit::Changed
            }
            KeyCode::Char('a') if ctrl => {
                self.cursor = 0;
                Edit::Moved
            }
            KeyCode::Char('e') if ctrl => {
                self.cursor = self.text.len();
                Edit::Moved
            }
            KeyCode::Char(_) if ctrl => Edit::Ignored,
            KeyCode::Char(c) => {
                self.text.insert(self.cursor, c);
                self.cursor += c.len_utf8();
                Edit::Changed
            }
            KeyCode::Backspace if self.cursor > 0 => {
                let start = self.previous_boundary();
                self.text.replace_range(start..self.cursor, "");
                self.cursor = start;
                Edit::Changed
            }
            KeyCode::Delete if self.cursor < self.text.len() => {
                let end = self.next_boundary();
                self.text.replace_range(self.cursor..end, "");
                Edit::Changed
            }
            KeyCode::Left => {
                self.cursor = self.previous_boundary();
                Edit::Moved
            }
            KeyCode::Right => {
                self.cursor = self.next_boundary();
                Edit::Moved
            }
            KeyCode::Home => {
                self.cursor = 0;
                Edit::Moved
            }
            KeyCode::End => {
                self.cursor = self.text.len();
                Edit::Moved
            }
            KeyCode::Backspace | KeyCode::Delete => Edit::Moved,
            _ => Edit::Ignored,
        }
    }

    /// Characters before the cursor, for placing it on screen.
    pub fn cursor_column(&self) -> usize {
        self.text[..self.cursor].chars().count()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press(prompt: &mut Prompt, code: KeyCode) -> Edit {
        prompt.handle(&KeyEvent::new(code, KeyModifiers::NONE))
    }

    fn ctrl(prompt: &mut Prompt, c: char) -> Edit {
        prompt.handle(&KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL))
    }

    #[test]
    fn edits_text_around_the_cursor() {
        let mut prompt = Prompt::new("nh");
        for c in " növ".chars() {
            assert_eq!(press(&mut prompt, KeyCode::Char(c)), Edit::Changed);
        }
        assert_eq!(prompt.text, "nh növ");
        press(&mut prompt, KeyCode::Left);
        press(&mut prompt, KeyCode::Left);
        assert_eq!(prompt.cursor_column(), 4);
        press(&mut prompt, KeyCode::Backspace);
        assert_eq!(prompt.text, "nh öv");
        press(&mut prompt, KeyCode::Delete);
        assert_eq!(prompt.text, "nh v");
        press(&mut prompt, KeyCode::End);
        ctrl(&mut prompt, 'w');
        assert_eq!(prompt.text, "nh ");
        ctrl(&mut prompt, 'w');
        assert_eq!(prompt.text, "");
        assert_eq!(press(&mut prompt, KeyCode::Backspace), Edit::Moved);
        prompt = Prompt::new("one two");
        press(&mut prompt, KeyCode::Home);
        press(&mut prompt, KeyCode::Right);
        ctrl(&mut prompt, 'u');
        assert_eq!((prompt.text.as_str(), prompt.cursor), ("ne two", 0));
        assert_eq!(press(&mut prompt, KeyCode::Enter), Edit::Accept);
        assert_eq!(press(&mut prompt, KeyCode::Esc), Edit::Cancel);
        assert_eq!(ctrl(&mut prompt, 'x'), Edit::Ignored);
    }
}

//! Help, the log viewer and rebuild details, drawn over the current view.

use super::{detail, theme, widgets::title};
use crate::app::{App, BINDINGS, Group, Hits, LogView, Overlay, is_error};
use ratatui::{
    Frame,
    layout::{Alignment, Constraint, Flex, Layout, Rect},
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{Block, BorderType, Clear, Padding, Paragraph, Wrap},
};

pub fn draw(frame: &mut Frame, app: &App, hits: &mut Hits) {
    match &app.overlay {
        None => {}
        Some(Overlay::Help { scroll }) => draw_help(frame, *scroll, hits),
        Some(Overlay::Log(log)) => draw_log(frame, log, hits),
        Some(Overlay::Inspect { tail }) => draw_inspect(frame, app, tail),
    }
}

fn centered(area: Rect, width: u16, height: u16) -> Rect {
    let [area] = Layout::horizontal([Constraint::Length(width.min(area.width))])
        .flex(Flex::Center)
        .areas(area);
    let [area] = Layout::vertical([Constraint::Length(height.min(area.height))])
        .flex(Flex::Center)
        .areas(area);
    area
}

fn overlay_block(heading: Line<'_>) -> Block<'_> {
    Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(Style::new().fg(theme::ACCENT))
        .title(heading)
        .padding(Padding::horizontal(1))
}

const MOUSE: [(&str, &str); 6] = [
    ("hover", "tooltip with the rebuild's figures"),
    ("click", "select; double-click a row for its log"),
    ("drag", "zoom the chart to a range"),
    ("wheel", "zoom the chart; Shift or tilt pans"),
    ("right-click", "pin as baseline"),
    ("headers", "click a column to sort, again to reverse"),
];

const FILTER: [(&str, &str); 5] = [
    ("nh nov", "every word must match"),
    ("!failed", "exclude a word"),
    (">5m <30s", "longer or shorter builds"),
    ("2026-11-22", "a date; also weekdays, months"),
    ("lock 4ce5", "lock updates; a revision prefix"),
];

fn help_group(group: Group) -> Vec<Line<'static>> {
    let mut lines = vec![Line::styled(group.label(), theme::strong())];
    for binding in BINDINGS.iter().filter(|b| b.group == group) {
        lines.push(Line::from(vec![
            Span::styled(format!("  {:<15}", binding.keys_label()), theme::key()),
            Span::raw(binding.text),
        ]));
    }
    lines
}

fn help_pairs(heading: &'static str, pairs: &[(&'static str, &'static str)]) -> Vec<Line<'static>> {
    let mut lines = vec![Line::styled(heading, theme::strong())];
    for (key, text) in pairs {
        lines.push(Line::from(vec![
            Span::styled(format!("  {key:<15}"), theme::key()),
            Span::raw(*text),
        ]));
    }
    lines
}

fn draw_help(frame: &mut Frame, scroll: usize, hits: &mut Hits) {
    let mut sections: Vec<Vec<Line>> = Group::ALL.iter().map(|g| help_group(*g)).collect();
    sections.push(help_pairs("Mouse", &MOUSE));
    sections.push(help_pairs("Filter syntax after /", &FILTER));
    sections.push(vec![
        Line::styled("Methods", theme::strong()),
        Line::styled(
            "  Outliers: modified z-score > 3.5 on log durations.",
            theme::muted(),
        ),
        Line::styled(
            "  Trend: Theil–Sen slope. Levels: binary segmentation.",
            theme::muted(),
        ),
        Line::styled(
            "  Compare: Hodges–Lehmann shift, Mann–Whitney test.",
            theme::muted(),
        ),
    ]);
    let screen = frame.area();
    let columns = if screen.width >= 120 { 2 } else { 1 };
    let column_width = 58u16;
    // Balance the sections over the columns by height.
    let total: usize = sections.iter().map(|s| s.len() + 1).sum();
    let mut split: Vec<Vec<Line>> = vec![Vec::new(); columns];
    let mut used = 0;
    for section in sections {
        let column = if columns == 2 && used >= total / 2 {
            1
        } else {
            0
        };
        used += section.len() + 1;
        if !split[column].is_empty() {
            split[column].push(Line::from(""));
        }
        split[column].extend(section);
    }
    let height = split.iter().map(Vec::len).max().unwrap_or(0) as u16 + 2;
    let width = column_width * columns as u16 + 4;
    let area = centered(screen, width, height);
    let visible = usize::from(area.height.saturating_sub(2));
    let longest = height as usize - 2;
    let max_scroll = longest.saturating_sub(visible);
    hits.help_height = Some(max_scroll);
    let scroll = scroll.min(max_scroll);
    frame.render_widget(Clear, area);
    let footer = if max_scroll > 0 {
        "j/k scroll · any other key closes"
    } else {
        "any key closes"
    };
    let block = overlay_block(title([Span::styled(
        "Keys, mouse and filters",
        theme::title(),
    )]))
    .title_bottom(title([Span::styled(footer, theme::muted())]).alignment(Alignment::Right));
    let inner = block.inner(area);
    frame.render_widget(block, area);
    let areas = Layout::horizontal(vec![Constraint::Length(column_width); columns])
        .spacing(2)
        .split(inner);
    for (lines, area) in split.into_iter().zip(areas.iter()) {
        frame.render_widget(Paragraph::new(lines).scroll((scroll as u16, 0)), *area);
    }
}

/// Splits a line into spans that highlight search matches.
fn highlighted<'a>(line: &'a str, needle: Option<&str>, base: Style) -> Vec<Span<'a>> {
    let Some(needle) = needle.filter(|n| !n.is_empty()) else {
        return vec![Span::styled(line, base)];
    };
    let lower = line.to_lowercase();
    let needle = needle.to_lowercase();
    // Lowercasing can change byte lengths outside ASCII; fall back to no highlight.
    if lower.len() != line.len() {
        return vec![Span::styled(line, base)];
    }
    let mut spans = Vec::new();
    let mut from = 0;
    while let Some(found) = lower[from..].find(&needle) {
        let start = from + found;
        let end = start + needle.len();
        if !line.is_char_boundary(start) || !line.is_char_boundary(end) {
            break;
        }
        spans.push(Span::styled(&line[from..start], base));
        spans.push(Span::styled(
            &line[start..end],
            Style::new()
                .fg(theme::ACCENT)
                .add_modifier(Modifier::REVERSED | Modifier::BOLD),
        ));
        from = end;
    }
    spans.push(Span::styled(&line[from..], base));
    spans
}

fn line_style(line: &str) -> Style {
    let lower = line.to_ascii_lowercase();
    if is_error(line) {
        Style::new().fg(theme::FAILED)
    } else if lower.contains("warning") {
        Style::new().fg(theme::ACCENT)
    } else if lower.starts_with("nixos ")
        || lower.starts_with("built system")
        || lower.starts_with("these ")
    {
        theme::strong()
    } else if lower.starts_with("building '") || lower.starts_with("copying path") {
        theme::muted()
    } else {
        Style::new()
    }
}

fn draw_log(frame: &mut Frame, log: &LogView, hits: &mut Hits) {
    let screen = frame.area();
    let area = centered(
        screen,
        screen.width.saturating_sub(4),
        screen.height.saturating_sub(2),
    );
    let height = usize::from(area.height.saturating_sub(2));
    hits.log_height = Some(height.max(1));
    let top = log.top.min(log.lines.len());
    let bottom = (top + height).min(log.lines.len());
    let number_width = log.lines.len().max(1).to_string().len();
    let needle = log.search.as_ref().map(|s| s.query.as_str());
    let current = log
        .search
        .as_ref()
        .and_then(|s| s.current.map(|c| s.matches[c]));
    let lines: Vec<Line> = log.lines[top..bottom]
        .iter()
        .enumerate()
        .map(|(offset, line)| {
            let index = top + offset;
            let number_style = if current == Some(index) {
                Style::new().fg(theme::ACCENT).add_modifier(Modifier::BOLD)
            } else {
                theme::muted()
            };
            let text: &str = if log.wrap {
                line
            } else {
                let skip = line
                    .char_indices()
                    .nth(log.left)
                    .map_or(line.len(), |(i, _)| i);
                &line[skip..]
            };
            let mut spans = vec![Span::styled(
                format!("{:>number_width$} ", index + 1),
                number_style,
            )];
            spans.extend(highlighted(text, needle, line_style(line)));
            Line::from(spans)
        })
        .collect();
    let name = log
        .path
        .file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    let position = if log.lines.is_empty() {
        "empty".to_owned()
    } else {
        format!("{}–{} of {}", top + 1, bottom, log.lines.len())
    };
    let mut footer = vec![Span::styled(position, theme::muted())];
    if log.truncated {
        footer.insert(
            0,
            Span::styled("tail only · ", Style::new().fg(theme::ACCENT)),
        );
    }
    if let Some(search) = &log.search {
        let found = match search.current {
            Some(c) => format!("match {} of {} · n/N  ", c + 1, search.matches.len()),
            None => "no matches  ".to_owned(),
        };
        footer.insert(0, Span::styled(found, Style::new().fg(theme::ACCENT)));
    }
    if log.left > 0 {
        footer.insert(0, Span::styled(format!("→{} · ", log.left), theme::muted()));
    }
    let hint = match &log.prompt {
        Some(prompt) => vec![
            Span::styled("/", theme::key()),
            Span::styled(prompt.text.clone(), theme::strong()),
            Span::styled("▏ ⏎ search · Esc cancel", theme::muted()),
        ],
        None => vec![Span::styled(
            "j/k scroll · / search · e error · w wrap · ←/→ · q close",
            theme::muted(),
        )],
    };
    frame.render_widget(Clear, area);
    let mut paragraph = Paragraph::new(lines).block(
        Block::bordered()
            .border_type(BorderType::Rounded)
            .border_style(Style::new().fg(theme::ACCENT))
            .title(title([
                Span::styled("Log ", theme::title()),
                Span::styled(name, theme::muted().add_modifier(Modifier::ITALIC)),
            ]))
            .title(title(hint).alignment(Alignment::Right))
            .title_bottom(title(footer).alignment(Alignment::Right)),
    );
    if log.wrap {
        paragraph = paragraph.wrap(Wrap { trim: false });
    }
    frame.render_widget(paragraph, area);
}

fn draw_inspect(frame: &mut Frame, app: &App, tail: &[String]) {
    let Some(position) = app.selected_position() else {
        return;
    };
    let screen = frame.area();
    let width = screen.width.saturating_sub(6).min(96);
    let mut lines = detail::lines(app, position, usize::from(width.saturating_sub(4)));
    // The end of the log fills whatever room the details leave.
    let room = usize::from(screen.height.saturating_sub(4)).saturating_sub(lines.len() + 2);
    if !tail.is_empty() && room >= 2 {
        lines.push(Line::from(""));
        lines.push(Line::styled("── end of log ", theme::muted()));
        let text_width = usize::from(width.saturating_sub(4));
        for line in &tail[tail.len().saturating_sub(room)..] {
            let short = shorten_store_paths(line);
            let clipped: String = short.chars().take(text_width).collect();
            lines.push(Line::styled(clipped, line_style(line)));
        }
    }
    let height = (lines.len() as u16 + 2).min(screen.height.saturating_sub(2));
    let area = centered(screen, width, height);
    frame.render_widget(Clear, area);
    let block = overlay_block(detail::heading(app, position)).title_bottom(
        title([Span::styled(
            "j/k browse · ⏎ log · any other key closes",
            theme::muted(),
        )])
        .alignment(Alignment::Right),
    );
    frame.render_widget(
        Paragraph::new(lines)
            .wrap(Wrap { trim: false })
            .block(block),
        area,
    );
}

/// `/nix/store/<32-character hash>-name` reads as `…-name`; the hash is
/// noise when skimming what was built.
pub fn shorten_store_paths(line: &str) -> String {
    const PREFIX: &str = "/nix/store/";
    let mut out = String::with_capacity(line.len());
    let mut rest = line;
    while let Some(at) = rest.find(PREFIX) {
        let after = &rest[at + PREFIX.len()..];
        let hash = after.as_bytes().get(..33);
        let hashed =
            hash.is_some_and(|h| h[32] == b'-' && h[..32].iter().all(u8::is_ascii_alphanumeric));
        if hashed {
            out.push_str(&rest[..at]);
            out.push('…');
            rest = &after[32..];
        } else {
            out.push_str(&rest[..at + PREFIX.len()]);
            rest = after;
        }
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn highlights_every_match() {
        let spans = highlighted("error: Error here", Some("error"), Style::new());
        let marked: Vec<&str> = spans
            .iter()
            .filter(|s| s.style.add_modifier.contains(Modifier::REVERSED))
            .map(|s| s.content.as_ref())
            .collect();
        assert_eq!(marked, ["error", "Error"]);
        assert_eq!(highlighted("plain", None, Style::new()).len(), 1);
        // Non-ASCII case changes fall back without panicking.
        assert_eq!(highlighted("İstanbul", Some("i"), Style::new()).len(), 1);
    }

    #[test]
    fn shortens_store_paths() {
        assert_eq!(
            shorten_store_paths(
                "building '/nix/store/4iybnd03hbc0nr32h01rlhymbyhfl3gh-unit.drv'..."
            ),
            "building '…-unit.drv'..."
        );
        assert_eq!(
            shorten_store_paths("/nix/store/short-x"),
            "/nix/store/short-x"
        );
        assert_eq!(shorten_store_paths("plain"), "plain");
    }
}

//! Prints one frame of the interactive view as text, for checking layouts
//! without a terminal: `cargo run --example screen -- TIMES.csv 120 40 2i`
//! renders 120×40 after pressing `2` and `i`.

use build_times::{analysis::Filter, app::App, ui};
use crossterm::event::{Event, KeyCode};
use ratatui::{Terminal, backend::TestBackend};
use std::path::PathBuf;

fn main() {
    let mut args = std::env::args().skip(1);
    let path = PathBuf::from(args.next().expect("TIMES.csv"));
    let width = args.next().map_or(120, |w| w.parse().expect("width"));
    let height = args.next().map_or(40, |h| h.parse().expect("height"));
    let keys = args.next().unwrap_or_default();
    let mut app = App::load(path, Filter::default()).expect("readable history");
    app.wait_for_logs();
    let mut terminal = Terminal::new(TestBackend::new(width, height)).expect("backend");
    terminal
        .draw(|frame| ui::render(frame, &mut app))
        .expect("draw");
    for key in keys.chars() {
        let code = match key {
            '\n' => KeyCode::Enter,
            '\u{1b}' => KeyCode::Esc,
            c => KeyCode::Char(c),
        };
        app.handle(Event::Key(code.into()));
        terminal
            .draw(|frame| ui::render(frame, &mut app))
            .expect("draw");
    }
    let buffer = terminal.backend().buffer();
    for y in 0..buffer.area.height {
        let line: String = (0..buffer.area.width)
            .map(|x| buffer[(x, y)].symbol())
            .collect();
        println!("{}", line.trim_end());
    }
}

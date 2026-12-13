//! Terminal setup and the event loop.

use crate::{
    app::{App, Flow},
    ui,
};
use crossterm::{
    event::{
        self, DisableBracketedPaste, DisableMouseCapture, EnableBracketedPaste, EnableMouseCapture,
    },
    execute,
};
use std::{
    io::{self, stdout},
    time::{Duration, Instant},
};

/// How often the history file is checked for new records.
const WATCH: Duration = Duration::from_secs(1);
/// How often background log reading is checked on while it runs.
const BUSY: Duration = Duration::from_millis(50);

fn release() {
    let _ = execute!(stdout(), DisableMouseCapture, DisableBracketedPaste);
}

pub fn run(mut app: App) -> io::Result<()> {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        release();
        previous(info);
    }));
    // Restores the terminal on panic as well, after the hook above.
    let mut terminal = ratatui::init();
    let result = execute!(stdout(), EnableMouseCapture, EnableBracketedPaste)
        .and_then(|()| event_loop(&mut terminal, &mut app));
    release();
    ratatui::restore();
    result
}

fn event_loop(terminal: &mut ratatui::DefaultTerminal, app: &mut App) -> io::Result<()> {
    let mut redraw = true;
    let mut next_watch = Instant::now() + WATCH;
    loop {
        if redraw {
            terminal.draw(|frame| ui::render(frame, app))?;
            redraw = false;
        }
        let until_watch = next_watch.saturating_duration_since(Instant::now());
        let timeout = if app.busy() {
            until_watch.min(BUSY)
        } else {
            until_watch
        };
        if event::poll(timeout)? {
            // Handle everything queued before drawing, so fast mouse motion
            // or key repeat costs one frame rather than one per event.
            loop {
                match app.handle(event::read()?) {
                    Flow::Quit => return Ok(()),
                    Flow::Redraw => redraw = true,
                    Flow::Idle => {}
                }
                if !event::poll(Duration::ZERO)? {
                    break;
                }
            }
        }
        redraw |= app.tick() == Flow::Redraw;
        if Instant::now() >= next_watch {
            redraw |= app.watch() == Flow::Redraw;
            next_watch = Instant::now() + WATCH;
        }
    }
}

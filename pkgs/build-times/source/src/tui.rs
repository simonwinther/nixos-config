//! Terminal setup and the event loop.

use crate::{
    app::{App, Flow},
    ui,
};
use crossterm::{
    event::{self, DisableMouseCapture, EnableMouseCapture},
    execute,
};
use std::{
    io::{self, stdout},
    time::{Duration, Instant},
};

/// How often the history file is checked for new records.
const TICK: Duration = Duration::from_secs(1);

pub fn run(mut app: App) -> io::Result<()> {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let _ = execute!(stdout(), DisableMouseCapture);
        previous(info);
    }));
    // Restores the terminal on panic as well, after the hook above.
    let mut terminal = ratatui::init();
    let result =
        execute!(stdout(), EnableMouseCapture).and_then(|()| event_loop(&mut terminal, &mut app));
    let _ = execute!(stdout(), DisableMouseCapture);
    ratatui::restore();
    result
}

fn event_loop(terminal: &mut ratatui::DefaultTerminal, app: &mut App) -> io::Result<()> {
    let mut redraw = true;
    let mut next_tick = Instant::now() + TICK;
    loop {
        if redraw {
            terminal.draw(|frame| ui::draw(frame, app))?;
            redraw = false;
        }
        let timeout = next_tick.saturating_duration_since(Instant::now());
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
        if Instant::now() >= next_tick {
            redraw |= app.tick() == Flow::Redraw;
            next_tick = Instant::now() + TICK;
        }
    }
}

use super::*;
use crate::{
    app::{ChartStyle, Overlay, XAxis},
    fixtures::{SAMPLE, daily, sample_app},
};
use crossterm::event::{Event, KeyCode};
use ratatui::{Terminal, backend::TestBackend};

pub fn screen(app: &mut App, width: u16, height: u16) -> String {
    let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
    terminal.draw(|f| render(f, app)).unwrap();
    let buffer = terminal.backend().buffer();
    (0..buffer.area.height)
        .map(|y| {
            (0..buffer.area.width)
                .map(|x| buffer[(x, y)].symbol())
                .collect::<String>()
                + "\n"
        })
        .collect()
}

fn press(app: &mut App, code: KeyCode) {
    app.handle(Event::Key(code.into()));
}

#[test]
fn renders_every_view_at_many_sizes() {
    let mut app = sample_app("ui-sizes", SAMPLE);
    for (w, h) in [(44, 14), (60, 20), (100, 30), (120, 40), (200, 60)] {
        for tab in Tab::ALL {
            app.tab = tab;
            let text = screen(&mut app, w, h);
            assert!(text.contains("build-times"), "{w}×{h}\n{text}");
        }
        app.tab = Tab::Timeline;
        assert!(screen(&mut app, w, h).contains("1m 30s"), "{w}×{h}");
    }
    assert!(screen(&mut app, 30, 10).contains("too small"));
}

#[test]
fn shows_details_tooltips_and_overlays() {
    let mut app = sample_app("ui-details", SAMPLE);
    let text = screen(&mut app, 140, 40);
    assert!(text.contains("nh"));
    assert!(text.contains("10m 22s"));
    assert!(text.contains("vs p50"));
    let plot = app.hits.plot.expect("plot geometry");
    app.hover = Some(ratatui::layout::Position::new(plot.area.x, plot.area.y + 1));
    let text = screen(&mut app, 140, 40);
    assert!(
        text.contains("Mon 02 Nov") || text.contains("Sun 02 Nov"),
        "{text}"
    );
    press(&mut app, KeyCode::Char('?'));
    let help = screen(&mut app, 130, 50);
    assert!(help.contains("Filter syntax"), "{help}");
    assert!(help.contains("style: auto, bars, lines, dots"));
    press(&mut app, KeyCode::Esc);
    press(&mut app, KeyCode::Char('2'));
    let text = screen(&mut app, 140, 40);
    assert!(text.contains("Percentiles"));
    assert!(text.contains("By tool"));
    assert!(text.contains("pinned"));
    assert!(text.contains("Daily build"), "{text}");
    press(&mut app, KeyCode::Char('i'));
    assert!(matches!(app.overlay, Some(Overlay::Inspect { .. })));
    assert!(screen(&mut app, 80, 30).contains("Rebuild 3 of 3"));
}

#[test]
fn bars_stack_activation_and_highlight_the_selection() {
    let mut app = sample_app("ui-bars", SAMPLE);
    let mut terminal = Terminal::new(TestBackend::new(120, 40)).unwrap();
    terminal.draw(|f| render(f, &mut app)).unwrap();
    let plot = app.hits.plot.unwrap();
    let buffer = terminal.backend().buffer();
    let colors: Vec<_> = (plot.area.top()..plot.area.bottom())
        .flat_map(|y| (plot.area.left()..plot.area.right()).map(move |x| (x, y)))
        .map(|(x, y)| &buffer[(x, y)])
        .filter(|cell| cell.symbol() == "█")
        .map(|cell| cell.fg)
        .collect();
    assert!(colors.contains(&theme::BUILD), "build bars");
    assert!(colors.contains(&theme::ACTIVATION), "stacked activation");
    assert!(colors.contains(&theme::ACCENT), "selected bar");
    // The selected table row keeps its bar visible.
    let row = app.hits.table.y + (app.cursor - app.table_offset) as u16;
    let bar: Vec<_> = (0..buffer.area.width)
        .map(|x| &buffer[(x, row)])
        .filter(|cell| cell.symbol() == "█")
        .collect();
    assert!(!bar.is_empty());
    assert!(
        bar.iter()
            .all(|cell| cell.fg == theme::ACCENT && !cell.modifier.contains(Modifier::REVERSED))
    );
}

#[test]
fn every_chart_style_and_axis_renders() {
    let text = daily(90, |day| {
        if day % 17 == 0 {
            3000
        } else {
            60 + day * 37 % 200
        }
    });
    let mut app = sample_app("ui-styles", &text);
    for style in [
        ChartStyle::Auto,
        ChartStyle::Bars,
        ChartStyle::Lines,
        ChartStyle::Dots,
    ] {
        for axis in [XAxis::Sequence, XAxis::Time] {
            for log in [false, true] {
                app.style = style;
                app.x_axis = axis;
                app.log_scale = log;
                let screen = screen(&mut app, 150, 45);
                assert!(
                    screen.contains("Build"),
                    "{style:?} {axis:?} {log}\n{screen}"
                );
            }
        }
    }
    app.apply(Action::ZoomIn);
    let zoomed = screen(&mut app, 150, 45);
    assert!(zoomed.contains("zoom 2.0×"), "{zoomed}");
    assert!(app.hits.overview.is_some());
    app.apply(Action::NextSmoother);
    app.apply(Action::ShowTab(Tab::Compare));
    let compare = screen(&mut app, 150, 45);
    assert!(compare.contains("Compare"), "{compare}");
}

#[test]
fn compare_tab_shows_groups_and_verdicts() {
    let text = daily(40, |day| if day > 20 { 400 } else { 90 } + day * 37 % 23);
    let mut app = sample_app("ui-compare", &text);
    app.apply(Action::ShowTab(Tab::Compare));
    let text = screen(&mut app, 140, 45);
    assert!(text.contains("level shift"), "{text}");
    assert!(text.contains("typically"), "{text}");
    assert!(
        text.contains("p < 0.001") || text.contains("p = 0.00"),
        "{text}"
    );
    app.apply(Action::CycleVersus);
    app.apply(Action::CycleVersus);
    app.apply(Action::CycleVersus);
    let tools = screen(&mut app, 140, 45);
    assert!(tools.contains("No comparison"), "{tools}");
}

#[test]
fn filter_prompt_and_empty_views_keep_rendering() {
    let mut app = sample_app("ui-empty", SAMPLE);
    press(&mut app, KeyCode::Char('/'));
    for c in "zzz".chars() {
        press(&mut app, KeyCode::Char(c));
    }
    let text = screen(&mut app, 100, 30);
    assert!(text.contains("No rebuilds match"), "{text}");
    assert!(text.contains("/zzz"), "{text}");
    press(&mut app, KeyCode::Esc);
    app.filter.period = Period::Last(3600);
    app.now = crate::fixtures::at("2030-01-01T00:00:00Z");
    app.apply(Action::ToggleFailed);
    let text = screen(&mut app, 100, 30);
    assert!(text.contains("No rebuilds match"), "{text}");
    std::fs::write(&app.path, "2026-11-02T17:00:00Z,build,5,1\n").unwrap();
    app.apply(Action::Reload);
    assert!(screen(&mut app, 120, 40).contains("No successful timed builds yet"));
}

#[test]
fn log_viewer_searches_and_wraps() {
    let dir = std::env::temp_dir().join(format!("build-times-{}-ui-log", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let started = crate::fixtures::at("2026-11-04T10:00:00Z");
    let log = dir.join(format!(
        "{}-1.log",
        crate::logs::log_stamp(started).unwrap()
    ));
    let body: String = (0..200)
        .map(|i| format!("building thing {i} {}\n", "x".repeat(i % 150)))
        .collect();
    std::fs::write(&log, body + "error: final failure\n").unwrap();
    let mut app = sample_app("ui-log", SAMPLE);
    press(&mut app, KeyCode::Enter);
    let text = screen(&mut app, 100, 30);
    assert!(text.contains("error: final failure"), "{text}");
    press(&mut app, KeyCode::Char('/'));
    for c in "thing 42".chars() {
        press(&mut app, KeyCode::Char(c));
    }
    press(&mut app, KeyCode::Enter);
    let text = screen(&mut app, 100, 30);
    assert!(text.contains("match 1 of 1"), "{text}");
    press(&mut app, KeyCode::Char('w'));
    press(&mut app, KeyCode::Char('l'));
    screen(&mut app, 60, 20);
    std::fs::remove_file(log).unwrap();
}

#[test]
fn many_rebuilds_render_and_scroll() {
    let mut text = String::new();
    for i in 0..5000i64 {
        let started = 1_760_000_000 + i * 3600;
        let time = chrono::DateTime::from_timestamp(started, 0).unwrap();
        let seconds = 30 + (i * 7919) % 900;
        let exit = i32::from(i % 17 == 0);
        let stamp = time.format("%Y-%m-%dT%H:%M:%SZ");
        text += &format!("{stamp},build,{seconds},{exit}\n");
        text += &format!("{stamp},activate,{},0\n", seconds % 40);
    }
    let mut app = sample_app("ui-many", &text);
    app.apply(Action::ToggleFailed);
    for action in [
        Action::First,
        Action::PageDown,
        Action::ZoomIn,
        Action::ToggleTimeAxis,
        Action::ToggleLogScale,
        Action::NextSmoother,
        Action::ShowTab(Tab::Statistics),
        Action::ShowTab(Tab::Compare),
        Action::ShowTab(Tab::Timeline),
    ] {
        app.apply(action);
        let screen = screen(&mut app, 160, 50);
        assert!(screen.contains("build-times"));
    }
    assert!(app.table_offset > 0 || app.cursor < app.hits.table_rows);
    let selected = app.selected().unwrap().clone();
    assert!(
        app.visible_positions()
            .contains(&app.selected_position().unwrap())
    );
    assert_eq!(app.selected().unwrap(), &selected);
}

#[test]
fn random_sizes_and_input_never_panic() {
    let text = daily(45, |day| 30 + day * 7919 % 900);
    let mut app = sample_app("ui-monkey", &text);
    let keys: Vec<KeyCode> = "jkhlJKgGoOeEcwW+-[]0tyaxsmfpbvi123?"
        .chars()
        .map(KeyCode::Char)
        .chain([KeyCode::Esc, KeyCode::Enter])
        .collect();
    let mut state: u64 = 0x9e37_79b9_7f4a_7c15;
    let mut random = move |n: u64| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state % n
    };
    for _ in 0..400 {
        let key = keys[random(keys.len() as u64) as usize];
        if app.handle(Event::Key(key.into())) == crate::app::Flow::Quit {
            app.overlay = None;
        }
        let (w, h) = (20 + random(200) as u16, 5 + random(70) as u16);
        screen(&mut app, w, h);
        if let Some(plot) = app.hits.plot {
            app.hover = Some(ratatui::layout::Position::new(
                plot.area.x + random(u64::from(plot.area.width)) as u16,
                plot.area.y,
            ));
        }
    }
}

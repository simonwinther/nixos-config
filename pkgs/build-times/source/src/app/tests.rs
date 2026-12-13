use super::*;
use crate::fixtures::{SAMPLE, daily, sample_app};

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

fn type_text(app: &mut App, text: &str) {
    for c in text.chars() {
        app.handle(key(KeyCode::Char(c)));
    }
}

fn order_seconds(app: &App) -> Vec<u32> {
    app.order
        .iter()
        .map(|&p| app.rebuild_at(p as usize).seconds)
        .collect()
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
    assert_eq!(order_seconds(&app), [622, 90, 45]);
    // Right arrow follows time, not the table.
    app.handle(key(KeyCode::Right));
    assert_eq!(app.selected().unwrap().seconds, 45);
    app.handle(key(KeyCode::Char('S')));
    assert_eq!(order_seconds(&app), [45, 90, 622]);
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
fn header_clicks_sort_and_reverse() {
    let mut app = sample_app("header-sort", SAMPLE);
    app.hits.headers = vec![(Rect::new(10, 5, 8, 1), SortKey::Build)];
    app.handle(mouse(MouseEventKind::Down(MouseButton::Left), 12, 5));
    assert_eq!((app.sort, app.descending), (SortKey::Build, true));
    app.handle(mouse(MouseEventKind::Down(MouseButton::Left), 12, 5));
    assert_eq!((app.sort, app.descending), (SortKey::Build, false));
    assert_eq!(order_seconds(&app), [45, 90, 622]);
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
    let rows = app.analysis.rows.clone();
    app.handle(key(KeyCode::Char('m')));
    assert_eq!(app.metric, Metric::Activation);
    // Switching metric keeps the analysis and the selection.
    assert_eq!(app.analysis.rows, rows);
    assert_eq!(app.selected().unwrap().seconds, 90);
}

#[test]
fn typing_a_filter_narrows_live_and_escape_restores() {
    let mut app = sample_app("query", SAMPLE);
    app.handle(key(KeyCode::Char('/')));
    assert!(app.filtering.is_some());
    type_text(&mut app, "pinned");
    assert_eq!(app.analysis.rows.len(), 2);
    // Keys go to the prompt, not to actions.
    assert_eq!(app.handle(key(KeyCode::Char('q'))), Flow::Redraw);
    assert_eq!(app.analysis.rows.len(), 0);
    app.handle(key(KeyCode::Backspace));
    app.handle(key(KeyCode::Enter));
    assert!(app.filtering.is_none());
    assert_eq!(app.filter.query.text(), "pinned");
    app.handle(key(KeyCode::Char('/')));
    type_text(&mut app, " >10m");
    assert_eq!(app.analysis.rows.len(), 1);
    app.handle(key(KeyCode::Esc));
    assert_eq!(app.filter.query.text(), "pinned");
    assert_eq!(app.analysis.rows.len(), 2);
    // Esc in the main view clears the filter before it quits.
    assert_eq!(app.handle(key(KeyCode::Esc)), Flow::Redraw);
    assert!(app.filter.query.is_empty());
    assert_eq!(app.analysis.rows.len(), 3);
    assert_eq!(app.handle(key(KeyCode::Esc)), Flow::Quit);
    app.handle(key(KeyCode::Char('/')));
    app.handle(Event::Paste("nh\n".into()));
    assert_eq!(app.analysis.rows.len(), 1);
}

#[test]
fn zoom_pan_and_reset() {
    let mut text = String::new();
    for day in 1..=30 {
        text += &format!("2026-11-{day:02}T10:00:00Z,build,{},0\n", 60 + day);
    }
    let mut app = sample_app("zoom", &text);
    app.handle(key(KeyCode::Char('+')));
    assert_eq!(
        app.viewport,
        Viewport {
            start: 0.5,
            end: 1.0
        }
    );
    app.handle(key(KeyCode::Char('+')));
    assert_eq!(
        app.viewport,
        Viewport {
            start: 0.75,
            end: 1.0
        }
    );
    assert_eq!(app.visible_positions(), 22..30);
    app.handle(key(KeyCode::Char('[')));
    assert!(app.viewport.start < 0.75);
    // Selecting the first rebuild pans it into view.
    app.handle(key(KeyCode::Char('g')));
    assert_eq!(app.viewport.start, 0.0);
    app.handle(key(KeyCode::Esc));
    assert!(!app.viewport.is_zoomed());
    for _ in 0..20 {
        app.handle(key(KeyCode::Char('+')));
    }
    assert!(app.visible_positions().len() >= 2);
    app.handle(key(KeyCode::Char('0')));
    assert!(!app.viewport.is_zoomed());
}

#[test]
fn mouse_selects_zooms_pans_and_pins_on_the_chart() {
    let text = daily(21, |day| 60 + day);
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
    let view = app.viewport;
    assert!(
        (view.start - 0.25).abs() < 0.05 && (view.end - 0.75).abs() < 0.05,
        "{view:?}"
    );
    app.handle(mouse(MouseEventKind::ScrollRight, 30, 5));
    assert!(app.viewport.start > view.start);
    app.handle(key(KeyCode::Char('0')));
    app.handle(mouse(MouseEventKind::ScrollUp, 50, 5));
    assert!(
        app.viewport.end > 0.99 && app.viewport.start > 0.4,
        "{:?}",
        app.viewport
    );
    assert_eq!(
        app.handle(mouse(MouseEventKind::Moved, 20, 5)),
        Flow::Redraw
    );
    assert_eq!(app.handle(mouse(MouseEventKind::Moved, 20, 5)), Flow::Idle);
    app.handle(mouse(MouseEventKind::Down(MouseButton::Right), 30, 5));
    assert_eq!(app.pinned_position(), Some(10));
    // Clicking the overview strip recentres the zoom window.
    app.hits.overview = Some(Rect::new(10, 12, 40, 1));
    app.handle(mouse(MouseEventKind::Down(MouseButton::Left), 10, 12));
    app.handle(mouse(MouseEventKind::Up(MouseButton::Left), 10, 12));
    assert_eq!(app.viewport.start, 0.0);
}

#[test]
fn table_clicks_and_buttons() {
    let mut app = sample_app("clicks", SAMPLE);
    app.hits.table = Rect::new(0, 20, 80, 5);
    app.hits.table_rows = 5;
    app.handle(mouse(MouseEventKind::Down(MouseButton::Left), 5, 20));
    assert_eq!(app.cursor, 0);
    // Below the last row does nothing.
    app.handle(mouse(MouseEventKind::Down(MouseButton::Left), 5, 24));
    assert_eq!(app.cursor, 0);
    app.hits.buttons = vec![(Rect::new(0, 0, 10, 1), Action::CycleMetric)];
    app.handle(mouse(MouseEventKind::Down(MouseButton::Left), 3, 0));
    assert_eq!(app.metric, Metric::Activation);
    app.handle(mouse(MouseEventKind::Down(MouseButton::Right), 5, 21));
    assert_eq!(app.pinned_position(), Some(1));
}

#[test]
fn pins_a_baseline_and_finds_outliers_and_failures() {
    let mut text = String::new();
    for day in 1..=20 {
        let seconds = if day == 7 { 5000 } else { 60 + day * 37 % 23 };
        let exit = u8::from(day == 12);
        text += &format!("2026-11-{day:02}T10:00:00Z,build,{seconds},{exit}\n");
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
    assert!(!app.filter.include_failed);
    app.handle(key(KeyCode::Char('e')));
    assert!(app.filter.include_failed);
    assert!(!app.selected().unwrap().succeeded());
    assert_eq!(app.status.as_ref().unwrap().level, Level::Error);
}

#[test]
fn smoothers_charts_and_comparisons_cycle() {
    let text = daily(30, |day| if day > 15 { 400 } else { 90 } + day * 37 % 23);
    let mut app = sample_app("cycles", &text);
    assert_eq!(app.smoother(), Smoother::Median(5));
    app.handle(key(KeyCode::Char('W')));
    assert_eq!(app.smoother(), Smoother::Off);
    app.handle(key(KeyCode::Char('W')));
    assert_eq!(app.smoother(), Smoother::Levels);
    assert_eq!(app.view().levels.len(), 2);
    assert_eq!(app.smoothed().len(), 30);
    app.handle(key(KeyCode::Char('c')));
    assert_eq!(app.style, ChartStyle::Bars);
    app.handle(key(KeyCode::Char('3')));
    let comparison = app.comparison().as_ref().unwrap();
    assert!(comparison.basis.contains("level shift"));
    assert!(comparison.contrast(Metric::Build).significant());
    app.handle(key(KeyCode::Char('v')));
    assert_eq!(app.versus, Versus::Recent(7 * crate::analysis::DAY));
    app.handle(key(KeyCode::Tab));
    assert_eq!(app.tab, Tab::Timeline);
    app.handle(key(KeyCode::BackTab));
    assert_eq!(app.tab, Tab::Compare);
}

#[test]
fn reload_follows_new_rebuilds_and_survives_bad_files() {
    let mut app = sample_app("reload", SAMPLE);
    let mut text = SAMPLE.to_owned();
    text += "2026-11-05T10:00:00Z,build,33,0,nh\n";
    fs::write(&app.path, &text).unwrap();
    app.reload(false);
    assert_eq!(app.selected().unwrap().seconds, 33);
    assert!(app.status.as_ref().unwrap().text.contains("1 rebuild"));
    app.handle(key(KeyCode::Char('g')));
    app.handle(key(KeyCode::Char('b')));
    text += "2026-11-06T10:00:00Z,build,34,0,nh\n";
    fs::write(&app.path, &text).unwrap();
    assert_eq!(app.watch(), Flow::Redraw);
    assert_eq!(app.selected().unwrap().seconds, 622);
    assert_eq!(
        app.pinned.map(|i| app.history.rebuilds[i as usize].seconds),
        Some(622)
    );
    fs::write(&app.path, "2026-11-02T17:00:00Z,build,5,1\n").unwrap();
    app.handle(key(KeyCode::Char('r')));
    assert_eq!(app.status.as_ref().unwrap().level, Level::Error);
    assert_eq!(app.history.successful_builds(), 5);
    fs::remove_file(&app.path).unwrap();
    app.reload(true);
    assert_eq!(app.status.as_ref().unwrap().level, Level::Error);
    assert_eq!(app.watch(), Flow::Idle);
}

#[test]
fn opens_logs_inspects_and_reads_facts() {
    let dir = std::env::temp_dir().join(format!("build-times-{}-logs", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let first = crate::fixtures::at("2026-11-02T16:29:46Z");
    let stamp = logs::log_stamp(first).unwrap();
    let log = dir.join(format!("{stamp}-42.log"));
    fs::write(
        &log,
        "Revision: abcdef0123\nthese 7 derivations will be built:\none\n\u{1b}[31merror:\u{1b}[0m two\r\nthree\rfour\n",
    )
    .unwrap();
    let mut app = sample_app("logs", SAMPLE);
    assert!(!app.busy());
    app.handle(key(KeyCode::Char('g')));
    assert_eq!(app.selected().unwrap().started, first);
    assert_eq!(app.logs.facts.get(first).unwrap().derivations, Some(7));
    app.handle(key(KeyCode::Enter));
    let Some(Overlay::Log(view)) = &app.overlay else {
        panic!("log not opened: {:?}", app.status.as_ref().map(|s| &s.text));
    };
    assert_eq!(view.lines[2..], ["one", "error: two", "four"]);
    app.handle(key(KeyCode::Char('k')));
    assert!(app.overlay.is_some());
    app.handle(key(KeyCode::Esc));
    assert!(app.overlay.is_none());
    app.handle(key(KeyCode::Char('i')));
    let Some(Overlay::Inspect { tail }) = &app.overlay else {
        panic!("details not opened");
    };
    assert_eq!(tail.last().map(String::as_str), Some("four"));
    // Browsing within the details keeps them open.
    app.handle(key(KeyCode::Char('j')));
    assert!(matches!(app.overlay, Some(Overlay::Inspect { .. })));
    app.handle(key(KeyCode::Esc));
    app.handle(key(KeyCode::Char('G')));
    app.handle(key(KeyCode::Enter));
    assert!(app.overlay.is_none());
    assert!(app.status.as_ref().unwrap().text.contains("No log"));
    fs::remove_file(log).unwrap();
}

#[test]
fn random_input_never_panics() {
    let mut text = daily(60, |day| 30 + day * 7919 % 900);
    text += "2026-12-05T10:00:00Z,build,5,1,nh\n2026-12-06T10:00:00Z,update,300,0\n";
    let mut app = sample_app("monkey", &text);
    app.hits.plot = Some(Plot {
        area: Rect::new(5, 3, 60, 12),
        x: [0.0, 61.0],
        y: [0.0, 1000.0],
    });
    app.hits.table = Rect::new(0, 20, 80, 10);
    app.hits.table_rows = 10;
    let keys: Vec<KeyCode> = "jkhlJKgGoOeEcwW+-[]0tyaxsSmfpbvir123/? q"
        .chars()
        .map(KeyCode::Char)
        .chain([
            KeyCode::Esc,
            KeyCode::Enter,
            KeyCode::Tab,
            KeyCode::Backspace,
        ])
        .collect();
    let mut state: u64 = 0x2545_f491_4f6c_dd1d;
    let mut random = move |n: u64| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state % n
    };
    for _ in 0..3000 {
        let event = match random(4) {
            0 | 1 => key(keys[random(keys.len() as u64) as usize]),
            2 => mouse(
                [
                    MouseEventKind::Moved,
                    MouseEventKind::ScrollUp,
                    MouseEventKind::ScrollDown,
                    MouseEventKind::Down(MouseButton::Left),
                    MouseEventKind::Drag(MouseButton::Left),
                    MouseEventKind::Up(MouseButton::Left),
                    MouseEventKind::Down(MouseButton::Right),
                ][random(7) as usize],
                random(90) as u16,
                random(35) as u16,
            ),
            _ => Event::Resize(80, 30),
        };
        if app.handle(event) == Flow::Quit {
            app.overlay = None;
            app.filtering = None;
        }
        app.tick();
        if let Some(p) = app.selected_position() {
            assert!(p < app.analysis.rows.len());
        }
        assert!(app.viewport.start >= 0.0 && app.viewport.end <= 1.0 + 1e-9);
    }
}

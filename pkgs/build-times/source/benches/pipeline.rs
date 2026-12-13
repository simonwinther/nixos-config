//! End-to-end timings without a benchmarking dependency.
//!
//! `cargo bench` measures each stage over a large synthetic history;
//! `cargo test --benches` runs every stage once on a small one as a smoke test.

use build_times::{
    analysis::{Analysis, Filter, Metric},
    app::{Action, App},
    history::History,
    report, ui,
};
use ratatui::{Terminal, backend::TestBackend};
use std::{
    hint::black_box,
    time::{Duration, Instant},
};

/// A history shaped like real use: mostly quick rebuilds, occasional slow
/// ones, a few failures, nh runs and activations.
fn synthetic(rebuilds: usize) -> String {
    let mut text = String::with_capacity(rebuilds * 72);
    let mut state: u64 = 0x2545_f491_4f6c_dd1d;
    let mut random = move || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state
    };
    let mut started: i64 = 1_700_000_000;
    for _ in 0..rebuilds {
        started += 600 + (random() % 172_800) as i64;
        let time = chrono::DateTime::from_timestamp(started, 0).unwrap();
        let stamp = time.format("%Y-%m-%dT%H:%M:%SZ");
        let seconds = match random() % 20 {
            0 => 1200 + random() % 2400,
            1..=4 => 300 + random() % 600,
            _ => 20 + random() % 120,
        };
        let exit = u8::from(random() % 12 == 0);
        let via = if random() % 4 == 0 { ",nh" } else { "" };
        text += &format!("{stamp},build,{seconds},{exit}{via}\n");
        if exit == 0 && random() % 3 != 0 {
            text += &format!("{stamp},activate,{},0{via}\n", 5 + random() % 60);
        }
    }
    text
}

fn measure(name: &str, iterations: u32, mut run: impl FnMut()) {
    run();
    let start = Instant::now();
    for _ in 0..iterations {
        run();
    }
    let each = start.elapsed() / iterations;
    println!("{name:<44} {:>12}", format_duration(each));
}

fn format_duration(d: Duration) -> String {
    let nanos = d.as_nanos();
    match nanos {
        0..1_000 => format!("{nanos} ns"),
        1_000..1_000_000 => format!("{:.1} µs", nanos as f64 / 1e3),
        _ => format!("{:.2} ms", nanos as f64 / 1e6),
    }
}

fn main() {
    let full = std::env::args().any(|a| a == "--bench");
    let sizes: &[usize] = if full {
        &[100, 10_000, 200_000]
    } else {
        &[200]
    };
    let iterations = |size: usize| {
        if full {
            (2_000_000 / size.max(1)).clamp(3, 2000) as u32
        } else {
            1
        }
    };
    let dir = std::env::temp_dir().join(format!("build-times-bench-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    for &size in sizes {
        let text = synthetic(size);
        let n = iterations(size);
        println!("── {size} rebuilds ({} KiB)", text.len() / 1024);
        measure("parse", n, || {
            black_box(History::parse(black_box(&text)));
        });
        let history = History::parse(&text);
        let now = history.rebuilds.last().unwrap().started;
        measure("analyse (filter, stats, outliers, trend)", n, || {
            black_box(Analysis::new(
                &history,
                &Filter::default(),
                Metric::Build,
                5,
                now,
            ));
        });
        measure("report", n, || {
            let style = report::Style {
                color: false,
                width: 100,
            };
            black_box(report::render(&history, &Filter::default(), &style, now));
        });
        let path = dir.join(format!("times-{size}.csv"));
        std::fs::write(&path, &text).unwrap();
        measure("load app from disk", n, || {
            black_box(App::load(path.clone(), Filter::default()).unwrap());
        });
        let mut app = App::load(path.clone(), Filter::default()).unwrap();
        app.apply(Action::ToggleFailed);
        let mut terminal = Terminal::new(TestBackend::new(200, 60)).unwrap();
        for (name, tab) in [
            (
                "draw timeline 200×60",
                Action::ShowTab(build_times::app::Tab::Timeline),
            ),
            (
                "draw statistics 200×60",
                Action::ShowTab(build_times::app::Tab::Statistics),
            ),
        ] {
            app.apply(tab);
            measure(name, n, || {
                terminal.draw(|frame| ui::draw(frame, &mut app)).unwrap();
            });
        }
        app.apply(Action::ShowTab(build_times::app::Tab::Timeline));
        measure("draw after moving selection", n, || {
            app.apply(Action::Up(1));
            terminal.draw(|frame| ui::draw(frame, &mut app)).unwrap();
        });
        measure("change metric (recompute)", n, || {
            app.apply(Action::CycleMetric);
        });
    }
    std::fs::remove_dir_all(dir).ok();
}

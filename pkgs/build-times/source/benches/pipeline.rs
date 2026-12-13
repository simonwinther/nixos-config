//! End-to-end timings without a benchmarking dependency.
//!
//! `cargo bench` measures each stage over growing synthetic histories;
//! `cargo test --benches` runs every stage once on a small one as a smoke test.

use build_times::{
    analysis::{Analysis, Filter, Metric, Query, Smoother},
    app::{Action, App, Tab},
    compare::{self, Versus},
    history::History,
    logs::{Facts, LogFacts},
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

/// A build log like the ones `nixos-rebuild-desktop` writes.
fn synthetic_log(derivations: usize) -> String {
    let mut text = String::from(
        "NixOS lambda: build. Log: /state/x.log\nRepository: /home/user/nixos-config\n\
         Revision: 4ce555e50409fa41e29b4ce3033b92eddaf46878\n\
         Lock SHA256: 55d88a8ab45486e09c423fcbdb08b08e78848008604a85fe80a3a2f141b2dda6  flake.lock\n",
    );
    text += &format!("these {derivations} derivations will be built:\n");
    for i in 0..derivations {
        text += &format!("  /nix/store/{i:032}-package-{i}.drv\n");
    }
    for i in 0..derivations {
        text += &format!("building '/nix/store/{i:032}-package-{i}.drv'...\n");
    }
    text += "Built system: /nix/store/pwyy7ycirsyv8lish42x24wa576rqinq-nixos-system-lambda-26.05.20261115.b349185\n";
    text
}

fn measure(name: &str, iterations: u32, mut run: impl FnMut()) {
    run();
    let start = Instant::now();
    for _ in 0..iterations {
        run();
    }
    let each = start.elapsed() / iterations;
    println!("{name:<46} {:>12}", format_duration(each));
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
    let log = synthetic_log(700);
    println!("── one 700-derivation log ({} KiB)", log.len() / 1024);
    measure("read log facts", if full { 200 } else { 1 }, || {
        black_box(LogFacts::parse(black_box(&log)));
    });
    for &size in sizes {
        let text = synthetic(size);
        let n = iterations(size);
        println!("── {size} rebuilds ({} KiB)", text.len() / 1024);
        measure("parse", n, || {
            black_box(History::parse(black_box(&text)));
        });
        let history = History::parse(&text);
        let now = history.rebuilds.last().unwrap().started;
        let facts = Facts::default();
        let analyse =
            |filter: &Filter| Analysis::new(&history, filter, &facts, Smoother::Median(5), now);
        measure("analyse (filter, percentiles, tools)", n, || {
            black_box(analyse(&Filter::default()));
        });
        measure("metric view (outliers, trend, levels, buckets)", n, || {
            let analysis = analyse(&Filter::default());
            black_box(analysis.view(&history, Metric::Build));
        });
        let analysis = analyse(&Filter::default());
        analysis.view(&history, Metric::Build);
        measure("cached metric view", n, || {
            black_box(analysis.view(&history, Metric::Build));
        });
        measure("rolling median(5)", n, || {
            let mut analysis = analyse(&Filter::default());
            analysis.set_smoother(Smoother::Median(5));
            black_box(analysis.smoothed(&history, Metric::Build));
        });
        let query = Filter {
            query: Query::parse("nh >5m"),
            ..Filter::default()
        };
        measure("analyse with a text and duration filter", n, || {
            black_box(analyse(&query));
        });
        measure("compare before / after", n, || {
            black_box(compare::compare(&history, &analysis, Versus::Split, None, now).ok());
        });
        let scope = report::Scope {
            history: &history,
            filter: &Filter::default(),
            facts: &facts,
            metric: Metric::Build,
            last: None,
            now,
        };
        let style = report::Style {
            color: false,
            width: 100,
        };
        measure("text report", n, || {
            black_box(report::render(&scope, &style));
        });
        let last = report::Scope {
            last: Some(20),
            ..scope
        };
        measure("text report, last 20", n, || {
            black_box(report::render(&last, &style));
        });
        measure("json report", n, || {
            black_box(report::render_json(&scope, "times.csv"));
        });
        let path = dir.join(format!("times-{size}.csv"));
        std::fs::write(&path, &text).unwrap();
        measure("load app from disk", n, || {
            black_box(App::load(path.clone(), Filter::default()).unwrap());
        });
        let mut app = App::load(path.clone(), Filter::default()).unwrap();
        app.wait_for_logs();
        app.apply(Action::ToggleFailed);
        let mut terminal = Terminal::new(TestBackend::new(200, 60)).unwrap();
        for (name, tab) in [
            ("draw timeline 200×60", Tab::Timeline),
            ("draw statistics 200×60", Tab::Statistics),
            ("draw compare 200×60", Tab::Compare),
        ] {
            app.apply(Action::ShowTab(tab));
            measure(name, n, || {
                terminal.draw(|frame| ui::render(frame, &mut app)).unwrap();
            });
        }
        app.apply(Action::ShowTab(Tab::Timeline));
        measure("draw after moving selection", n, || {
            app.apply(Action::Up(1));
            terminal.draw(|frame| ui::render(frame, &mut app)).unwrap();
        });
        app.apply(Action::ZoomIn);
        app.apply(Action::ZoomIn);
        measure("draw zoomed with overview", n, || {
            app.apply(Action::Up(1));
            terminal.draw(|frame| ui::render(frame, &mut app)).unwrap();
        });
        measure("change metric (cached views)", n, || {
            app.apply(Action::CycleMetric);
        });
        measure("change period (new analysis)", n, || {
            app.apply(Action::CyclePeriod);
        });
    }
    std::fs::remove_dir_all(dir).ok();
}

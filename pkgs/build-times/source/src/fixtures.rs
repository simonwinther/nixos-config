//! Shared test data.

use crate::history::{Timestamp, parse_timestamp};

pub const SAMPLE: &str = "\
2026-10-29T22:58:47Z,activate,3,1
2026-11-02T16:29:46Z,build,622,0
2026-11-02T16:40:21Z,activate,122,0
2026-11-02T16:50:00Z,activate,9,0
2026-11-02T17:00:00Z,build,5,1
2026-11-02T17:01:00Z,activate,7,0
garbage
2026-11-03T22:45:34Z,build,45,0
2026-11-04T10:00:00Z,build,90,0,nh
2026-11-04T10:01:30Z,activate,20,0,nh
";

pub fn at(text: &str) -> Timestamp {
    parse_timestamp(text).expect("valid timestamp")
}

/// An app over `text` in its own directory, since tests run concurrently,
/// with its logs already read.
pub fn sample_app(name: &str, text: &str) -> crate::app::App {
    let dir = std::env::temp_dir().join(format!("build-times-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("times.csv");
    std::fs::write(&path, text).unwrap();
    let mut app = crate::app::App::load(path, crate::analysis::Filter::default()).unwrap();
    app.wait_for_logs();
    app
}

/// `days` daily builds from 2 Oct 2026, with an activation each.
pub fn daily(days: u32, seconds: impl Fn(u32) -> u32) -> String {
    let mut text = String::new();
    for day in 1..=days {
        let date = chrono::NaiveDate::from_ymd_opt(2026, 10, 1).unwrap()
            + chrono::Days::new(u64::from(day));
        text += &format!("{date}T10:00:00Z,build,{},0\n", seconds(day));
        text += &format!("{date}T10:30:00Z,activate,{},0\n", 20 + day % 7);
    }
    text
}

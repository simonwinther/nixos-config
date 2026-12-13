//! Shared test data.

use crate::{
    analysis::Filter,
    app::App,
    history::{Timestamp, parse_timestamp},
};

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

/// An app over `text` in its own directory, since tests run concurrently.
pub fn sample_app(name: &str, text: &str) -> App {
    let dir = std::env::temp_dir().join(format!("build-times-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("times.csv");
    std::fs::write(&path, text).unwrap();
    App::load(path, Filter::default()).unwrap()
}

//! Rebuild history recorded in `times.csv`.
//!
//! `nixos-rebuild-desktop` appends one line per action and the `nh` wrapper
//! appends lines tagged with a fifth field:
//!
//! ```text
//! started,operation,seconds,exit[,via]
//! 2026-11-02T16:29:46Z,build,622,0
//! 2026-11-02T16:40:21Z,activate,122,0
//! 2026-11-04T10:00:00Z,build,90,0,nh
//! ```
//!
//! A successful `build` is paired with the first successful `activate` or
//! `boot` that follows it before the next build. An `update` is recorded as a
//! single fetch, build and switch, so it has no build/activation split.

use std::{fs, io, path::Path};

/// Seconds since the Unix epoch, UTC.
pub type Timestamp = i64;

/// The label of rebuilds recorded by `nixos-rebuild-desktop`, which builds the
/// pinned checkout with `--max-jobs 1 --cores 4`.
pub const PINNED: &str = "pinned";

/// Index into [`History::tools`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ToolId(pub u8);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Build,
    /// Fetch, build and switch recorded as one duration.
    Update,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActivationKind {
    Switch,
    Boot,
}

impl ActivationKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Switch => "switch",
            Self::Boot => "boot",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Activation {
    pub seconds: u32,
    pub kind: ActivationKind,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rebuild {
    pub started: Timestamp,
    /// The build duration, or the whole run for an [`Kind::Update`].
    pub seconds: u32,
    pub exit: i32,
    pub kind: Kind,
    pub tool: ToolId,
    pub activation: Option<Activation>,
    /// Activation attempts that failed before one succeeded (or none did).
    pub failed_activations: u16,
    /// One-based line in the source file, for diagnostics.
    pub line: u32,
}

impl Rebuild {
    pub fn succeeded(&self) -> bool {
        self.exit == 0
    }

    /// The build duration; updates do not record one separately.
    pub fn build_seconds(&self) -> Option<u32> {
        (self.kind == Kind::Build).then_some(self.seconds)
    }

    /// Build plus activation, or the whole update.
    pub fn total_seconds(&self) -> u32 {
        self.seconds + self.activation.map_or(0, |a| a.seconds)
    }
}

/// Lines that could not be read are skipped; the first few are remembered.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Diagnostics {
    pub malformed: usize,
    pub malformed_lines: Vec<u32>,
    /// Activations with no preceding successful build to attach to.
    pub orphan_activations: usize,
}

const REMEMBERED_MALFORMED_LINES: usize = 8;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct History {
    /// Ordered by start time; ties keep file order.
    pub rebuilds: Vec<Rebuild>,
    /// Tool names; index 0 is always [`PINNED`].
    pub tools: Vec<Box<str>>,
    pub diagnostics: Diagnostics,
}

impl History {
    pub fn load(path: &Path) -> io::Result<Self> {
        let bytes = fs::read(path)?;
        Ok(Self::parse(&String::from_utf8_lossy(&bytes)))
    }

    pub fn parse(text: &str) -> Self {
        let mut history = Self {
            rebuilds: Vec::with_capacity(text.len() / 40),
            tools: vec![PINNED.into()],
            diagnostics: Diagnostics::default(),
        };
        // The successful build that the next activation belongs to.
        let mut awaiting_activation: Option<usize> = None;
        for (index, raw) in text.lines().enumerate() {
            let line = u32::try_from(index + 1).unwrap_or(u32::MAX);
            let raw = raw.trim();
            if raw.is_empty() || (line == 1 && raw.starts_with("started,")) {
                continue;
            }
            let Some(record) = Record::parse(raw) else {
                history.malformed(line);
                continue;
            };
            match record.operation {
                "build" | "update" => {
                    let kind = if record.operation == "build" {
                        Kind::Build
                    } else {
                        Kind::Update
                    };
                    let tool = history.intern(record.via);
                    history.rebuilds.push(Rebuild {
                        started: record.started,
                        seconds: record.seconds,
                        exit: record.exit,
                        kind,
                        tool,
                        activation: None,
                        failed_activations: 0,
                        line,
                    });
                    awaiting_activation = (kind == Kind::Build && record.exit == 0)
                        .then(|| history.rebuilds.len() - 1);
                }
                "activate" | "boot" => {
                    let Some(index) = awaiting_activation else {
                        history.diagnostics.orphan_activations += 1;
                        continue;
                    };
                    let build = &mut history.rebuilds[index];
                    if record.exit == 0 {
                        build.activation = Some(Activation {
                            seconds: record.seconds,
                            kind: if record.operation == "boot" {
                                ActivationKind::Boot
                            } else {
                                ActivationKind::Switch
                            },
                        });
                        awaiting_activation = None;
                    } else {
                        build.failed_activations = build.failed_activations.saturating_add(1);
                    }
                }
                // `sync` and future operations are valid records without durations to chart.
                _ => {}
            }
        }
        // Records are appended when an action finishes, so a long run can be
        // written after a shorter one that started later.
        if !history.rebuilds.is_sorted_by_key(|r| r.started) {
            history.rebuilds.sort_by_key(|r| r.started);
        }
        history
    }

    fn malformed(&mut self, line: u32) {
        let diagnostics = &mut self.diagnostics;
        diagnostics.malformed += 1;
        if diagnostics.malformed_lines.len() < REMEMBERED_MALFORMED_LINES {
            diagnostics.malformed_lines.push(line);
        }
    }

    fn intern(&mut self, via: &str) -> ToolId {
        let name = if via.is_empty() { PINNED } else { via };
        if let Some(index) = self.tools.iter().position(|tool| &**tool == name) {
            return ToolId(index as u8);
        }
        // More than 255 distinct tools means the field is not a tool name.
        if self.tools.len() > usize::from(u8::MAX) {
            return ToolId(u8::MAX);
        }
        self.tools.push(name.into());
        ToolId((self.tools.len() - 1) as u8)
    }

    pub fn tool_name(&self, tool: ToolId) -> &str {
        self.tools.get(usize::from(tool.0)).map_or("?", |name| name)
    }

    pub fn tool_named(&self, name: &str) -> Option<ToolId> {
        let name = match name {
            "desktop" | "nixos-rebuild-desktop" | "" => PINNED,
            other => other,
        };
        self.tools
            .iter()
            .position(|tool| &**tool == name)
            .map(|index| ToolId(index as u8))
    }

    pub fn successful_builds(&self) -> usize {
        self.rebuilds
            .iter()
            .filter(|r| r.succeeded() && r.kind == Kind::Build)
            .count()
    }
}

struct Record<'a> {
    started: Timestamp,
    operation: &'a str,
    seconds: u32,
    exit: i32,
    via: &'a str,
}

impl<'a> Record<'a> {
    fn parse(line: &'a str) -> Option<Self> {
        let mut fields = line.split(',').map(str::trim);
        let started = parse_timestamp(fields.next()?)?;
        let operation = fields.next().filter(|op| !op.is_empty())?;
        let seconds = fields.next()?.parse().ok()?;
        let exit = fields.next()?.parse().ok()?;
        let via = fields.next().unwrap_or("");
        if fields.next().is_some() {
            return None;
        }
        Some(Self {
            started,
            operation,
            seconds,
            exit,
            via,
        })
    }
}

/// Parses the `YYYY-MM-DDTHH:MM:SSZ` form both recorders write without going
/// through a general RFC 3339 parser, and falls back to one for other offsets.
pub fn parse_timestamp(text: &str) -> Option<Timestamp> {
    let b = text.as_bytes();
    let shape = b.len() == 20
        && b[4] == b'-'
        && b[7] == b'-'
        && b[10] == b'T'
        && b[13] == b':'
        && b[16] == b':'
        && b[19] == b'Z';
    if !shape {
        return chrono::DateTime::parse_from_rfc3339(text)
            .ok()
            .map(|t| t.timestamp());
    }
    let number = |from: usize, to: usize| -> Option<i64> {
        b[from..to].iter().try_fold(0i64, |n, &c| {
            c.is_ascii_digit().then(|| n * 10 + i64::from(c - b'0'))
        })
    };
    let (year, month, day) = (number(0, 4)?, number(5, 7)?, number(8, 10)?);
    let (hour, minute, second) = (number(11, 13)?, number(14, 16)?, number(17, 19)?);
    if !(1..=12).contains(&month)
        || day < 1
        || day > days_in_month(year, month)
        || hour > 23
        || minute > 59
        || second > 60
    {
        return None;
    }
    Some(days_from_civil(year, month, day) * 86_400 + hour * 3600 + minute * 60 + second)
}

fn days_in_month(year: i64, month: i64) -> i64 {
    match month {
        2 if year % 4 == 0 && (year % 100 != 0 || year % 400 == 0) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// Days since 1970-01-01 in the proleptic Gregorian calendar (Howard Hinnant).
fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let year_of_era = year - era * 400;
    let month_index = (month + 9) % 12;
    let day_of_year = (153 * month_index + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

/// The log `nixos-rebuild-desktop` wrote for a run started at `started`:
/// `YYYYMMDDTHHMMSSZ-PID.log` beside `times.csv`.
pub fn log_stamp(started: Timestamp) -> Option<String> {
    let time = chrono::DateTime::from_timestamp(started, 0)?;
    Some(time.format("%Y%m%dT%H%M%SZ").to_string())
}

/// Finds run logs once; `nh` runs have none.
#[derive(Debug, Default)]
pub struct LogIndex {
    by_start: std::collections::HashMap<Timestamp, RunLog>,
}

#[derive(Debug)]
pub struct RunLog {
    pub path: std::path::PathBuf,
    pub bytes: u64,
}

impl LogIndex {
    pub fn scan(dir: &Path) -> Self {
        let mut by_start = std::collections::HashMap::new();
        let Ok(entries) = fs::read_dir(dir) else {
            return Self { by_start };
        };
        for entry in entries.flatten() {
            let name = entry.file_name();
            let Some(name) = name.to_str() else { continue };
            let Some((stamp, rest)) = name.split_once('-') else {
                continue;
            };
            if !rest.ends_with(".log") {
                continue;
            }
            if let Some(started) = parse_log_stamp(stamp) {
                let bytes = entry.metadata().map_or(0, |m| m.len());
                by_start.insert(
                    started,
                    RunLog {
                        path: entry.path(),
                        bytes,
                    },
                );
            }
        }
        Self { by_start }
    }

    pub fn get(&self, started: Timestamp) -> Option<&RunLog> {
        self.by_start.get(&started)
    }
}

fn parse_log_stamp(stamp: &str) -> Option<Timestamp> {
    let b = stamp.as_bytes();
    if b.len() != 16 || !stamp.is_ascii() || b[8] != b'T' || b[15] != b'Z' {
        return None;
    }
    parse_timestamp(&format!(
        "{}-{}-{}T{}:{}:{}Z",
        &stamp[0..4],
        &stamp[4..6],
        &stamp[6..8],
        &stamp[9..11],
        &stamp[11..13],
        &stamp[13..15]
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::SAMPLE;

    #[test]
    fn pairs_each_successful_build_with_its_first_activation() {
        let history = History::parse(SAMPLE);
        let ok: Vec<_> = history.rebuilds.iter().filter(|r| r.succeeded()).collect();
        assert_eq!(ok.len(), 3);
        assert_eq!(
            (ok[0].seconds, ok[0].activation.map(|a| a.seconds)),
            (622, Some(122))
        );
        assert_eq!((ok[1].seconds, ok[1].activation), (45, None));
        assert_eq!(history.tool_name(ok[1].tool), PINNED);
        assert_eq!(ok[2].activation.map(|a| a.seconds), Some(20));
        assert_eq!(history.tool_name(ok[2].tool), "nh");
    }

    #[test]
    fn keeps_failures_and_reports_malformed_lines() {
        let history = History::parse(SAMPLE);
        let failed: Vec<_> = history.rebuilds.iter().filter(|r| !r.succeeded()).collect();
        assert_eq!(failed.len(), 1);
        assert_eq!(failed[0].exit, 1);
        // An activation after a failed build is not attributed to it.
        assert_eq!(failed[0].activation, None);
        assert_eq!(history.diagnostics.malformed, 1);
        assert_eq!(history.diagnostics.malformed_lines, vec![7]);
        // Before any build, after a paired one, and after a failed one.
        assert_eq!(history.diagnostics.orphan_activations, 3);
        assert_eq!(history.successful_builds(), 3);
    }

    #[test]
    fn tolerates_crlf_blank_lines_header_and_bad_fields() {
        let text = "started,operation,seconds,exit,via\r\n\
            \r\n\
            2026-11-02T16:29:46Z,build,60,0\r\n\
            2026-11-02T16:29:46Z,build,-5,0\n\
            2026-13-02T16:29:46Z,build,5,0\n\
            2026-02-30T16:29:46Z,build,5,0\n\
            2026-11-02T16:29:46Z,,5,0\n\
            2026-11-02T16:29:46Z,build,5,0,nh,extra\n\
            2026-11-02T17:29:46+01:00,build,7,0\n";
        let history = History::parse(text);
        assert_eq!(history.rebuilds.len(), 2);
        assert_eq!(history.diagnostics.malformed, 5);
        assert_eq!(history.rebuilds[0].started, history.rebuilds[1].started);
    }

    #[test]
    fn pairs_failed_activations_boots_and_updates() {
        let text = "\
2026-11-04T10:00:00Z,build,90,0,nh
2026-11-04T10:01:30Z,activate,20,1,nh
2026-11-05T10:00:00Z,build,80,0,nh
2026-11-05T10:01:20Z,boot,12,0,nh
2026-11-06T10:00:00Z,update,300,0
2026-11-06T10:05:00Z,activate,10,0
";
        let history = History::parse(text);
        let r = &history.rebuilds;
        assert_eq!((r[0].activation, r[0].failed_activations), (None, 1));
        assert_eq!(
            r[1].activation,
            Some(Activation {
                seconds: 12,
                kind: ActivationKind::Boot
            })
        );
        assert_eq!(r[2].kind, Kind::Update);
        assert_eq!(r[2].build_seconds(), None);
        assert_eq!(r[2].total_seconds(), 300);
        assert_eq!(history.diagnostics.orphan_activations, 1);
    }

    #[test]
    fn sorts_out_of_order_records_by_start() {
        let text = "\
2026-11-04T12:00:00Z,build,5,0
2026-11-04T10:00:00Z,build,9000,0
";
        let history = History::parse(text);
        assert_eq!(history.rebuilds[0].seconds, 9000);
        assert_eq!(history.rebuilds[0].line, 2);
    }

    #[test]
    fn fast_timestamps_match_chrono() {
        for text in [
            "1970-01-01T00:00:00Z",
            "2000-02-29T12:34:56Z",
            "2026-12-31T23:59:59Z",
            "1969-07-20T20:17:40Z",
            "2400-03-01T00:00:00Z",
        ] {
            let expected = chrono::DateTime::parse_from_rfc3339(text)
                .unwrap()
                .timestamp();
            assert_eq!(parse_timestamp(text), Some(expected), "{text}");
        }
        assert_eq!(parse_timestamp("2026-02-29T00:00:00Z"), None);
        assert_eq!(parse_timestamp("2026-11-02T24:00:00Z"), None);
        assert_eq!(parse_timestamp("2026-11-0xT00:00:00Z"), None);
    }

    #[test]
    fn finds_logs_by_their_start_stamp() {
        let started = parse_timestamp("2026-10-29T22:55:27Z").unwrap();
        assert_eq!(log_stamp(started).as_deref(), Some("20261029T225527Z"));
        assert_eq!(parse_log_stamp("20261029T225527Z"), Some(started));
        let dir = std::env::temp_dir().join(format!("build-times-logs-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("20261029T225527Z-1969116.log"), "x").unwrap();
        fs::write(dir.join("times.csv"), "").unwrap();
        let index = LogIndex::scan(&dir);
        assert_eq!(index.get(started).map(|log| log.bytes), Some(1));
        assert!(index.get(started + 1).is_none());
        fs::remove_dir_all(dir).unwrap();
    }
}

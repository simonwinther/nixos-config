//! Run logs that `nixos-rebuild-desktop` keeps beside `times.csv`, named
//! `YYYYMMDDTHHMMSSZ-PID.log` after the run's start, and the facts they hold:
//! the source revision, the `flake.lock` hash, how much Nix had to build and
//! download, and why a run failed. `nh` runs keep no log here.
//!
//! Logs are read on a background thread, newest first, so the interface
//! starts at once and fills in details as they arrive.

use crate::history::{History, Timestamp};
use std::{
    collections::{HashMap, HashSet},
    fs::{self, File},
    io::{self, Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    sync::mpsc::{self, Receiver, Sender, TryRecvError},
    thread,
    time::{Duration, Instant},
};

/// The stamp a run log carries for a run started at `started`.
pub fn log_stamp(started: Timestamp) -> Option<String> {
    let time = chrono::DateTime::from_timestamp(started, 0)?;
    Some(time.format("%Y%m%dT%H%M%SZ").to_string())
}

fn parse_log_stamp(stamp: &str) -> Option<Timestamp> {
    let b = stamp.as_bytes();
    if b.len() != 16 || !stamp.is_ascii() || b[8] != b'T' || b[15] != b'Z' {
        return None;
    }
    crate::history::parse_timestamp(&format!(
        "{}-{}-{}T{}:{}:{}Z",
        &stamp[0..4],
        &stamp[4..6],
        &stamp[6..8],
        &stamp[9..11],
        &stamp[11..13],
        &stamp[13..15]
    ))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunLog {
    pub path: PathBuf,
    pub bytes: u64,
}

/// Run logs by start time, from one directory listing.
#[derive(Clone, Debug, Default)]
pub struct LogIndex {
    by_start: HashMap<Timestamp, RunLog>,
}

impl LogIndex {
    pub fn scan(dir: &Path) -> Self {
        let mut by_start = HashMap::new();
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

    pub fn len(&self) -> usize {
        self.by_start.len()
    }

    pub fn is_empty(&self) -> bool {
        self.by_start.is_empty()
    }
}

/// What a run log says about its run.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LogFacts {
    /// The Git commit that was built.
    pub revision: Option<Box<str>>,
    /// SHA-256 of `flake.lock`; a change means updated inputs.
    pub lock: Option<Box<str>>,
    /// The system closure, `/nix/store/…-nixos-system-HOST-VERSION`.
    pub system: Option<Box<str>>,
    /// Derivations Nix built rather than substituted.
    pub derivations: Option<u32>,
    /// Store paths fetched from caches, and their download size in bytes.
    pub fetched: Option<u32>,
    pub download: Option<u64>,
    /// The most specific explanation of a failure.
    pub error: Option<Box<str>>,
}

/// Script messages that explain a refused run better than any Nix output.
const SCRIPT_FAILURES: [&str; 10] = [
    "commit or stash",
    "unpublished commits",
    "already running",
    "Missing NixOS configuration",
    "must be the root",
    "Submodules are missing",
    "changed during the build",
    "differ from the recorded build",
    "No successful recorded build",
    "Update requires",
];
const ERROR_LENGTH: usize = 240;
/// Logs up to this size are read whole; larger ones by head and tail.
/// The plan comes after the header and the error at the end, so the middle
/// of a long build log can be skipped.
const FULL_READ: u64 = 1 << 20;
const HEAD_READ: u64 = 768 << 10;
const TAIL_READ: u64 = 128 << 10;

impl LogFacts {
    pub fn parse(text: &str) -> Self {
        let mut facts = Self::default();
        let mut nix_error: Option<&str> = None;
        let mut script_error: Option<&str> = None;
        let mut git_fatal: Option<&str> = None;
        for raw in text.lines() {
            // Store paths being listed, built or copied make up most of a
            // large log and hold nothing to extract.
            let lead = raw.trim_start();
            if lead.starts_with("/nix/store/")
                || lead.starts_with("building '")
                || lead.starts_with("copying path '")
            {
                continue;
            }
            // Progress output redraws with carriage returns; the last part stands.
            let line = raw
                .rsplit('\r')
                .find(|part| !part.trim().is_empty())
                .unwrap_or("")
                .trim();
            if let Some(rest) = line.strip_prefix("Revision: ") {
                // Updates print it again after fetching; the last one was built.
                facts.revision = Some(rest.trim().into());
            } else if let Some(rest) = line.strip_prefix("Lock SHA256: ") {
                facts.lock = rest.split_whitespace().next().map(Into::into);
            } else if let Some(rest) = line.strip_prefix("Built system: ") {
                facts.system = Some(rest.trim().into());
            } else if let Some(plan) = Plan::parse(line) {
                match plan {
                    Plan::Build(count) => {
                        facts.derivations = Some(facts.derivations.unwrap_or(0) + count);
                    }
                    Plan::Fetch(count, bytes) => {
                        facts.fetched = Some(facts.fetched.unwrap_or(0) + count);
                        if let Some(bytes) = bytes {
                            facts.download = Some(facts.download.unwrap_or(0) + bytes);
                        }
                    }
                }
            } else if let Some(rest) = line.strip_prefix("error:") {
                // Nix prints the root cause last in an error trace.
                if !rest.trim().is_empty() {
                    nix_error = Some(rest.trim());
                }
            } else if let Some(rest) = line.strip_prefix("fatal:") {
                if !rest.contains("run_command returned") {
                    git_fatal = Some(line);
                }
            } else if script_error.is_none() && SCRIPT_FAILURES.iter().any(|m| line.contains(m)) {
                script_error = Some(line.trim_end_matches(':'));
            }
        }
        facts.error = script_error.or(nix_error).or(git_fatal).map(|text| {
            let mut text = text.to_owned();
            if text.len() > ERROR_LENGTH {
                let cut = (0..=ERROR_LENGTH)
                    .rev()
                    .find(|i| text.is_char_boundary(*i))
                    .unwrap_or(0);
                text.truncate(cut);
                text.push('…');
            }
            text.into()
        });
        facts
    }

    pub fn read(path: &Path) -> io::Result<Self> {
        let mut file = File::open(path)?;
        let length = file.metadata()?.len();
        let mut bytes = Vec::with_capacity(length.min(FULL_READ) as usize);
        if length <= FULL_READ {
            file.read_to_end(&mut bytes)?;
        } else {
            (&mut file).take(HEAD_READ).read_to_end(&mut bytes)?;
            bytes.push(b'\n');
            file.seek(SeekFrom::Start(length - TAIL_READ))?;
            file.read_to_end(&mut bytes)?;
        }
        Ok(Self::parse(&String::from_utf8_lossy(&bytes)))
    }

    /// The NixOS version in the system closure's name, such as
    /// `26.05.20261115.b349185`.
    pub fn version(&self) -> Option<&str> {
        let system = self.system.as_deref()?;
        let name = system.rsplit('/').next()?;
        let after = name.split_once("-nixos-system-")?.1;
        // HOST-VERSION, where the host itself may contain dashes.
        let (_, version) = after.rsplit_once('-')?;
        version
            .starts_with(|c: char| c.is_ascii_digit())
            .then_some(version)
    }
}

enum Plan {
    Build(u32),
    Fetch(u32, Option<u64>),
}

impl Plan {
    /// `these 702 derivations will be built:`, `this path will be fetched
    /// (5.8 KiB download, 16.9 KiB unpacked):` and the like.
    fn parse(line: &str) -> Option<Self> {
        let (count, rest) = if let Some(rest) = line.strip_prefix("these ") {
            let (number, rest) = rest.split_once(' ')?;
            (number.parse().ok()?, rest)
        } else {
            (1, line.strip_prefix("this ")?)
        };
        if rest.starts_with("derivation") && rest.contains("will be built") {
            return Some(Self::Build(count));
        }
        if !(rest.starts_with("path") && rest.contains("will be fetched")) {
            return None;
        }
        let download = rest
            .split_once('(')
            .and_then(|(_, sizes)| sizes.split_once(" download"))
            .and_then(|(size, _)| parse_size(size.trim()));
        Some(Self::Fetch(count, download))
    }
}

/// `7.2 GiB`, `512 B` and the like, as Nix prints sizes.
fn parse_size(text: &str) -> Option<u64> {
    let (number, unit) = text.split_once(' ')?;
    let number: f64 = number.parse().ok()?;
    let scale = match unit {
        "B" => 1.0,
        "KiB" => 1024.0,
        "MiB" => 1024.0 * 1024.0,
        "GiB" => 1024.0 * 1024.0 * 1024.0,
        "TiB" => 1024.0 * 1024.0 * 1024.0 * 1024.0,
        _ => return None,
    };
    (number.is_finite() && number >= 0.0).then(|| (number * scale).round() as u64)
}

/// Facts by the start of the run whose log they came from, and what follows
/// from comparing runs.
#[derive(Clone, Debug, Default)]
pub struct Facts {
    by_start: HashMap<Timestamp, LogFacts>,
    /// Successful runs whose `flake.lock` differs from the previous
    /// successful run's: the first build after inputs were updated.
    lock_changed: HashSet<Timestamp>,
}

impl Facts {
    pub fn get(&self, started: Timestamp) -> Option<&LogFacts> {
        self.by_start.get(&started)
    }

    pub fn insert(&mut self, started: Timestamp, facts: LogFacts) {
        self.by_start.insert(started, facts);
    }

    pub fn len(&self) -> usize {
        self.by_start.len()
    }

    pub fn is_empty(&self) -> bool {
        self.by_start.is_empty()
    }

    pub fn lock_changed(&self, started: Timestamp) -> bool {
        self.lock_changed.contains(&started)
    }

    /// Recomputes what depends on several runs, after facts arrive.
    pub fn derive(&mut self, history: &History) {
        let mut changed = HashSet::new();
        let mut previous: Option<&str> = None;
        for rebuild in history.rebuilds.iter().filter(|r| r.succeeded()) {
            let Some(lock) = self.get(rebuild.started).and_then(|f| f.lock.as_deref()) else {
                continue;
            };
            if previous.is_some_and(|p| p != lock) {
                changed.insert(rebuild.started);
            }
            previous = Some(lock);
        }
        self.lock_changed = changed;
    }
}

/// Results the background reader sends as it goes.
pub enum Update {
    Index(LogIndex),
    Facts(Vec<(Timestamp, LogFacts)>),
}

/// Reads logs on a background thread; [`Enricher::poll`] collects results
/// without blocking.
pub struct Enricher {
    receiver: Receiver<Update>,
    done: bool,
}

/// Facts are sent in batches at most this often, so a large history costs
/// a handful of recomputations rather than one per log.
const BATCH_INTERVAL: Duration = Duration::from_millis(150);

impl Enricher {
    /// Lists `dir` and reads the logs of runs started at `wanted`, in order.
    pub fn spawn(dir: PathBuf, wanted: Vec<Timestamp>) -> Self {
        let (sender, receiver) = mpsc::channel();
        let spawned = {
            let (dir, wanted, sender) = (dir.clone(), wanted.clone(), sender.clone());
            thread::Builder::new()
                .name("build-times-logs".into())
                .spawn(move || read_all(&dir, &wanted, &sender))
        };
        if spawned.is_err() {
            // Without a thread, read inline; the details are still worth having.
            read_all(&dir, &wanted, &sender);
        }
        // The channel disconnects, marking the end, once the reader is done.
        drop(sender);
        Self {
            receiver,
            done: false,
        }
    }

    /// Everything received so far.
    pub fn poll(&mut self) -> Vec<Update> {
        let mut updates = Vec::new();
        loop {
            match self.receiver.try_recv() {
                Ok(update) => updates.push(update),
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    self.done = true;
                    break;
                }
            }
        }
        updates
    }

    pub fn is_done(&self) -> bool {
        self.done
    }

    /// Blocks until every log has been read.
    pub fn wait(self) -> Vec<Update> {
        self.receiver.iter().collect()
    }
}

fn read_all(dir: &Path, wanted: &[Timestamp], sender: &Sender<Update>) {
    let index = LogIndex::scan(dir);
    let paths: Vec<(Timestamp, PathBuf)> = wanted
        .iter()
        .filter_map(|t| index.get(*t).map(|log| (*t, log.path.clone())))
        .collect();
    if sender.send(Update::Index(index)).is_err() {
        return;
    }
    let mut batch = Vec::new();
    let mut sent = Instant::now();
    for (started, path) in paths {
        if let Ok(facts) = LogFacts::read(&path) {
            batch.push((started, facts));
        }
        if sent.elapsed() >= BATCH_INTERVAL && !batch.is_empty() {
            if sender
                .send(Update::Facts(std::mem::take(&mut batch)))
                .is_err()
            {
                return;
            }
            sent = Instant::now();
        }
    }
    if !batch.is_empty() {
        let _ = sender.send(Update::Facts(batch));
    }
}

/// Removes ANSI escape sequences and carriage-return redraws from log lines.
pub fn strip_terminal_codes(line: &str) -> String {
    let line = line
        .rsplit('\r')
        .find(|part| !part.is_empty())
        .unwrap_or("");
    let mut out = String::with_capacity(line.len());
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\u{1b}' => {
                if chars.next_if_eq(&'[').is_some() {
                    // CSI: parameters and intermediates, then one final byte.
                    for c in chars.by_ref() {
                        if ('@'..='~').contains(&c) {
                            break;
                        }
                    }
                } else if chars.next_if_eq(&']').is_some() {
                    // OSC: until BEL or ST.
                    while let Some(c) = chars.next() {
                        if c == '\u{7}' || (c == '\u{1b}' && chars.next_if_eq(&'\\').is_some()) {
                            break;
                        }
                    }
                } else {
                    chars.next();
                }
            }
            '\t' => out.push_str("    "),
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out
}

/// The last `count` non-empty lines of a log, cleaned for display.
pub fn tail(path: &Path, count: usize) -> io::Result<Vec<String>> {
    const WINDOW: u64 = 64 << 10;
    let mut file = File::open(path)?;
    let length = file.metadata()?.len();
    file.seek(SeekFrom::Start(length.saturating_sub(WINDOW)))?;
    let mut bytes = Vec::with_capacity(length.min(WINDOW) as usize);
    file.read_to_end(&mut bytes)?;
    let text = String::from_utf8_lossy(&bytes);
    let mut lines: Vec<String> = text
        .lines()
        .skip(usize::from(length > WINDOW))
        .map(strip_terminal_codes)
        .filter(|line| !line.trim().is_empty())
        .collect();
    let keep = lines.len().saturating_sub(count);
    lines.drain(..keep);
    Ok(lines)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::at;

    const BUILD_LOG: &str = "\
NixOS lambda: build. Log: /state/20261212T120925Z-166897.log
Repository: /home/user/nixos-config
Target: lambda
Activation: switch
Revision: 4ce555e50409fa41e29b4ce3033b92eddaf46878
Lock SHA256: 55d88a8ab45486e09c423fcbdb08b08e78848008604a85fe80a3a2f141b2dda6  flake.lock
Submodules (space = pinned, + = different, - = missing, U = conflict):
 44c501cabfed6060649ac3dbc48d3e8a1f85c095 dotfiles (heads/master)
remote: Counting objects:   5% (1/20)\r        remote: Counting objects: 100% (20/20), done.
these 702 derivations will be built:
  /nix/store/0vg050qkwxhv7qxphf79nnxfgiq94ri6-etc-UPower-UPower.conf.drv
these 2851 paths will be fetched (7.2 GiB download, 25.0 GiB unpacked):
  /nix/store/i1n765sfvfdl9zzxrrqcibz97lq2yhhz-pre-switch-checks
this path will be fetched (5.8 KiB download, 16.9 KiB unpacked):
building '/nix/store/ljdnschfpzxlrv9991g3qvipvi4ymsc1-nixos-system-lambda-26.05.20261115.b349185.drv'...
Built system: /nix/store/pwyy7ycirsyv8lish42x24wa576rqinq-nixos-system-lambda-26.05.20261115.b349185
NixOS lambda: build completed. Log: /state/20261212T120925Z-166897.log
";

    #[test]
    fn reads_revision_lock_plan_and_system() {
        let facts = LogFacts::parse(BUILD_LOG);
        assert_eq!(
            facts.revision.as_deref(),
            Some("4ce555e50409fa41e29b4ce3033b92eddaf46878")
        );
        assert_eq!(facts.lock.as_deref().map(|l| &l[..8]), Some("55d88a8a"));
        assert_eq!(facts.derivations, Some(702));
        assert_eq!(facts.fetched, Some(2852));
        let download = facts.download.unwrap();
        assert!(
            (7_730_000_000..7_740_000_000).contains(&download),
            "{download}"
        );
        assert_eq!(facts.version(), Some("26.05.20261115.b349185"));
        assert_eq!(facts.error, None);
    }

    #[test]
    fn explains_failures() {
        let dirty = "\
Revision: 88b1d26c15212136b740fcd2fe9a7fd7f1f77efd
Dirty submodule dotfiles; commit or stash changes first:
 M dictate/README.md
fatal: run_command returned non-zero status for dotfiles
.
NixOS lambda: update failed (exit 128). Details: /state/x.log
";
        assert_eq!(
            LogFacts::parse(dirty).error.as_deref(),
            Some("Dirty submodule dotfiles; commit or stash changes first")
        );
        let nix = "\
error:
       … while fetching the input 'git+file:///home/user/nixos-config'

       error: Cannot find Git revision '4e329af' in ref 'master'
NixOS lambda: build failed (exit 1). Details: /state/y.log
";
        assert_eq!(
            LogFacts::parse(nix).error.as_deref(),
            Some("Cannot find Git revision '4e329af' in ref 'master'")
        );
        let long = format!("error: {}", "é".repeat(400));
        let error = LogFacts::parse(&long).error.unwrap();
        assert!(error.ends_with('…') && error.len() <= ERROR_LENGTH + 4);
        let git = "fatal: unable to access 'https://example.invalid/': Could not resolve host\n";
        assert!(
            LogFacts::parse(git)
                .error
                .unwrap()
                .starts_with("fatal: unable")
        );
    }

    #[test]
    fn updates_report_the_revision_they_built() {
        let update = "\
Revision: 1111111111111111111111111111111111111111
Lock SHA256: aaaa  flake.lock
Synchronized source revisions:
Revision: 2222222222222222222222222222222222222222
Lock SHA256: bbbb  flake.lock
";
        let facts = LogFacts::parse(update);
        assert!(facts.revision.unwrap().starts_with('2'));
        assert_eq!(facts.lock.as_deref(), Some("bbbb"));
    }

    #[test]
    fn sizes_and_versions() {
        assert_eq!(parse_size("512 B"), Some(512));
        assert_eq!(parse_size("1.5 KiB"), Some(1536));
        assert_eq!(parse_size("2 PB"), None);
        let facts = LogFacts {
            system: Some("/nix/store/abc-nixos-system-my-host-26.05.20261115.b349185".into()),
            ..LogFacts::default()
        };
        assert_eq!(facts.version(), Some("26.05.20261115.b349185"));
        assert_eq!(LogFacts::default().version(), None);
    }

    #[test]
    fn marks_the_first_success_after_a_lock_change() {
        let history = History::parse(
            "2026-11-01T10:00:00Z,build,60,0\n\
             2026-11-02T10:00:00Z,build,600,1\n\
             2026-11-02T11:00:00Z,build,500,0\n\
             2026-11-03T10:00:00Z,build,50,0\n",
        );
        let mut facts = Facts::default();
        for (time, lock) in [
            ("2026-11-01T10:00:00Z", "a"),
            ("2026-11-02T10:00:00Z", "b"),
            ("2026-11-02T11:00:00Z", "b"),
            ("2026-11-03T10:00:00Z", "b"),
        ] {
            facts.insert(
                at(time),
                LogFacts {
                    lock: Some(lock.into()),
                    ..LogFacts::default()
                },
            );
        }
        facts.derive(&history);
        assert!(!facts.lock_changed(at("2026-11-01T10:00:00Z")));
        assert!(!facts.lock_changed(at("2026-11-02T10:00:00Z")));
        assert!(facts.lock_changed(at("2026-11-02T11:00:00Z")));
        assert!(!facts.lock_changed(at("2026-11-03T10:00:00Z")));
    }

    #[test]
    fn indexes_logs_and_reads_them_in_the_background() {
        let started = at("2026-10-29T22:55:27Z");
        assert_eq!(log_stamp(started).as_deref(), Some("20261029T225527Z"));
        assert_eq!(parse_log_stamp("20261029T225527Z"), Some(started));
        assert_eq!(parse_log_stamp("2026102XT225527Z"), None);
        let dir = std::env::temp_dir().join(format!("build-times-logs-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("20261029T225527Z-1969116.log"), BUILD_LOG).unwrap();
        fs::write(dir.join("times.csv"), "").unwrap();
        fs::write(dir.join("notes-x.txt"), "").unwrap();
        let index = LogIndex::scan(&dir);
        assert_eq!(index.len(), 1);
        assert_eq!(
            index.get(started).map(|log| log.bytes),
            Some(BUILD_LOG.len() as u64)
        );
        assert!(index.get(started + 1).is_none());
        let updates = Enricher::spawn(dir.clone(), vec![started, started + 1]).wait();
        let facts: Vec<_> = updates
            .into_iter()
            .filter_map(|u| match u {
                Update::Facts(batch) => Some(batch),
                Update::Index(_) => None,
            })
            .flatten()
            .collect();
        assert_eq!(facts.len(), 1);
        assert_eq!(facts[0].1.derivations, Some(702));
        let lines = tail(&dir.join("20261029T225527Z-1969116.log"), 2).unwrap();
        assert_eq!(lines.len(), 2);
        assert!(lines[1].starts_with("NixOS lambda: build completed"));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn strips_escapes_redraws_and_tabs() {
        assert_eq!(
            strip_terminal_codes("\u{1b}]8;;http://x\u{1b}\\link\u{1b}]8;;\u{7}\tend"),
            "link    end"
        );
        assert_eq!(
            strip_terminal_codes("\u{1b}[31merror:\u{1b}[0m two"),
            "error: two"
        );
        assert_eq!(strip_terminal_codes("three\rfour"), "four");
    }
}

//! Command-line arguments.

use crate::analysis::{Metric, Period, parse_date};
use crate::history::Timestamp;
use std::{ffi::OsString, path::PathBuf};

pub const USAGE: &str = "\
Usage: build-times [OPTIONS] [TIMES.csv]

Chart and analyse NixOS rebuild durations recorded by nixos-rebuild-desktop
(tool \"pinned\") and the nh wrapper (tool \"nh\").

Arguments:
  [TIMES.csv]          Duration log [default: $XDG_STATE_HOME/nixos-rebuild/times.csv]

Options:
  -r, --report         Print a text report instead of the interactive view
                       (the default when stdin or stdout is not a terminal)
  -i, --interactive    Always open the interactive view
      --json           Print the analysis as JSON
  -t, --tool NAME      Only rebuilds recorded by NAME (pinned, nh)
  -s, --since WHEN     Only rebuilds started within a span (12h, 7d, 4w, 6m, 1y)
                       or on or after a date (2026-11-01)
  -u, --until DATE     Only rebuilds started before DATE
  -q, --filter QUERY   Only rebuilds matching QUERY: words such as nh, nov or
                       failed, !word to exclude, >5m and <30s for durations
  -m, --metric NAME    Start with build, activation or total [default: build]
  -x, --failed         Include failed rebuilds in the table and report rows
  -n, --last N         List only the latest N rebuilds in the report
      --no-logs        Do not read run logs for revisions and derivations
      --color WHEN     Colour the report: auto, always or never [default: auto]
  -h, --help           Show this help
  -V, --version        Show the version

Keys in the interactive view are listed by ?.";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    #[default]
    Auto,
    Interactive,
    Report,
    Json,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Color {
    #[default]
    Auto,
    Always,
    Never,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Options {
    pub path: Option<PathBuf>,
    pub mode: Mode,
    pub color: Color,
    pub tool: Option<String>,
    pub period: Period,
    pub until: Option<Timestamp>,
    pub query: String,
    pub metric: Metric,
    pub include_failed: bool,
    pub last: Option<usize>,
    pub read_logs: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Command {
    Run(Options),
    Help,
    Version,
}

pub fn parse(args: impl IntoIterator<Item = OsString>) -> Result<Command, String> {
    let mut options = Options {
        read_logs: true,
        ..Options::default()
    };
    let mut args = args.into_iter();
    let mut positional_only = false;
    while let Some(arg) = args.next() {
        let text = arg.to_string_lossy();
        if positional_only || !text.starts_with('-') || text == "-" {
            if options.path.replace(PathBuf::from(&arg)).is_some() {
                return Err("only one TIMES.csv may be given".into());
            }
            continue;
        }
        let (flag, inline) = match text.split_once('=') {
            Some((flag, value)) if flag.starts_with("--") => {
                (flag.to_owned(), Some(value.to_owned()))
            }
            _ => (text.into_owned(), None),
        };
        let mut value = |name: &str| -> Result<String, String> {
            inline
                .clone()
                .or_else(|| args.next().map(|v| v.to_string_lossy().into_owned()))
                .ok_or_else(|| format!("{name} needs a value"))
        };
        match flag.as_str() {
            "--" => positional_only = true,
            "-h" | "--help" => return Ok(Command::Help),
            "-V" | "--version" => return Ok(Command::Version),
            "-r" | "--report" => options.mode = Mode::Report,
            "-i" | "--interactive" => options.mode = Mode::Interactive,
            "--json" => options.mode = Mode::Json,
            "-x" | "--failed" => options.include_failed = true,
            "--no-logs" => options.read_logs = false,
            "-t" | "--tool" => options.tool = Some(value("--tool")?),
            "-q" | "--filter" => options.query = value("--filter")?,
            "-s" | "--since" => {
                let span = value("--since")?;
                options.period = Period::parse(&span).ok_or_else(|| {
                    format!("invalid --since {span:?}; use e.g. 12h, 7d, 4w, 6m, 1y or 2026-11-01")
                })?;
            }
            "-u" | "--until" => {
                let date = value("--until")?;
                options.until = Some(parse_date(&date).ok_or_else(|| {
                    format!("invalid --until {date:?}; use a date such as 2026-12-01")
                })?);
            }
            "-m" | "--metric" => {
                let name = value("--metric")?;
                options.metric = Metric::ALL
                    .into_iter()
                    .find(|m| m.label() == name)
                    .ok_or_else(|| {
                        format!("invalid --metric {name:?}; use build, activation or total")
                    })?;
            }
            "-n" | "--last" => {
                let count = value("--last")?;
                options.last =
                    Some(count.parse().map_err(|_| {
                        format!("invalid --last {count:?}; use a number of rebuilds")
                    })?);
            }
            "--color" | "--colour" => {
                options.color = match value("--color")?.as_str() {
                    "auto" => Color::Auto,
                    "always" => Color::Always,
                    "never" => Color::Never,
                    other => {
                        return Err(format!(
                            "invalid --color {other:?}; use auto, always or never"
                        ));
                    }
                }
            }
            other => return Err(format!("unknown option {other}")),
        }
    }
    Ok(Command::Run(options))
}

/// `$XDG_STATE_HOME/nixos-rebuild/times.csv`, as `nixos-rebuild-desktop` writes it.
pub fn default_path() -> Option<PathBuf> {
    let state = std::env::var_os("XDG_STATE_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/state"))
        })?;
    Some(state.join("nixos-rebuild/times.csv"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(args: &[&str]) -> Result<Options, String> {
        match parse(args.iter().map(OsString::from))? {
            Command::Run(options) => Ok(options),
            other => Err(format!("{other:?}")),
        }
    }

    #[test]
    fn keeps_the_positional_path_interface() {
        let options = run(&["/state/times.csv"]).unwrap();
        assert_eq!(options.path, Some(PathBuf::from("/state/times.csv")));
        assert_eq!(options.mode, Mode::Auto);
        assert!(options.read_logs);
        assert_eq!(run(&[]).unwrap().path, None);
    }

    #[test]
    fn parses_flags_and_values() {
        let options = run(&[
            "-r",
            "--tool",
            "nh",
            "--since=7d",
            "--color",
            "never",
            "-x",
            "-n",
            "12",
            "-q",
            "nov >5m",
            "--metric",
            "total",
            "--no-logs",
            "f.csv",
        ])
        .unwrap();
        assert_eq!(options.mode, Mode::Report);
        assert_eq!(options.tool.as_deref(), Some("nh"));
        assert_eq!(options.period, Period::parse("7d").unwrap());
        assert_eq!(options.color, Color::Never);
        assert!(options.include_failed);
        assert_eq!(options.last, Some(12));
        assert_eq!(options.query, "nov >5m");
        assert_eq!(options.metric, Metric::Total);
        assert!(!options.read_logs);
        assert_eq!(run(&["--json"]).unwrap().mode, Mode::Json);
        assert!(matches!(
            run(&["--since", "2026-11-01"]).unwrap().period,
            Period::Since(_)
        ));
        assert!(run(&["--until", "2026-12-01"]).unwrap().until.is_some());
        assert_eq!(
            run(&["--", "-odd.csv"]).unwrap().path,
            Some(PathBuf::from("-odd.csv"))
        );
        assert_eq!(parse(["-h".into()]), Ok(Command::Help));
        assert_eq!(parse(["--version".into()]), Ok(Command::Version));
    }

    #[test]
    fn rejects_bad_input() {
        for args in [
            &["--since", "soon"][..],
            &["--tool"],
            &["--color=sometimes"],
            &["--bogus"],
            &["a.csv", "b.csv"],
            &["--until", "tomorrow"],
            &["--metric", "speed"],
            &["--last", "-1"],
        ] {
            assert!(run(args).is_err(), "{args:?}");
        }
    }
}

use build_times::{
    analysis::{Filter, Query},
    app::App,
    cli::{self, Color, Command, Mode, Options},
    history::History,
    logs::{Enricher, Facts, Update},
    report, tui,
};
use std::{
    fmt,
    io::{self, IsTerminal, Write},
    path::{Path, PathBuf},
    process::ExitCode,
};

/// Why the program stopped early.
enum Failure {
    /// The command line was wrong; the usage text follows.
    Usage(String),
    /// Nothing to analyse yet: not an error, but nothing was shown.
    Empty(PathBuf),
    Runtime(String),
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Self::Usage(message) => write!(f, "build-times: {message}\n\n{}", cli::USAGE),
            Self::Empty(path) => write!(f, "No successful timed builds yet: {}", path.display()),
            Self::Runtime(message) => write!(f, "build-times: {message}"),
        }
    }
}

impl Failure {
    fn code(&self) -> ExitCode {
        match self {
            Self::Usage(_) => ExitCode::from(2),
            Self::Empty(_) | Self::Runtime(_) => ExitCode::FAILURE,
        }
    }
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(failure) => {
            eprintln!("{failure}");
            failure.code()
        }
    }
}

fn run() -> Result<(), Failure> {
    let options = match cli::parse(std::env::args_os().skip(1)).map_err(Failure::Usage)? {
        Command::Run(options) => options,
        Command::Help => {
            println!("{}", cli::USAGE);
            return Ok(());
        }
        Command::Version => {
            println!("build-times {}", env!("CARGO_PKG_VERSION"));
            return Ok(());
        }
    };
    let path = options
        .path
        .clone()
        .or_else(cli::default_path)
        .ok_or_else(|| {
            Failure::Runtime("no TIMES.csv given and neither XDG_STATE_HOME nor HOME is set".into())
        })?;
    let history = match History::load(&path) {
        Ok(history) => history,
        Err(error) if error.kind() == io::ErrorKind::NotFound => History::default(),
        Err(error) => return Err(Failure::Runtime(format!("{}: {error}", path.display()))),
    };
    if history.successful_builds() == 0 {
        return Err(Failure::Empty(path));
    }
    let filter = filter(&options, &history)?;
    let interactive = match options.mode {
        Mode::Interactive => true,
        Mode::Report | Mode::Json => false,
        Mode::Auto => io::stdin().is_terminal() && io::stdout().is_terminal(),
    };
    if interactive {
        let mut app = App::new(path, history, filter);
        app.metric = options.metric;
        return tui::run(app).map_err(|e| Failure::Runtime(format!("terminal: {e}")));
    }
    let facts = if options.read_logs {
        read_logs(&path, &history)
    } else {
        Facts::default()
    };
    let scope = report::Scope {
        history: &history,
        filter: &filter,
        facts: &facts,
        metric: options.metric,
        last: options.last,
        now: chrono::Utc::now().timestamp(),
    };
    let text = if options.mode == Mode::Json {
        report::render_json(&scope, &path.to_string_lossy())
    } else {
        let mut text = report::render(&scope, &style(&options));
        text.push_str(&format!("Data: {}\n", path.display()));
        text
    };
    let mut out = io::stdout().lock();
    match out.write_all(text.as_bytes()).and_then(|()| out.flush()) {
        // A closed pipe (`| head`) is not an error worth reporting.
        Err(error) if error.kind() != io::ErrorKind::BrokenPipe => {
            Err(Failure::Runtime(error.to_string()))
        }
        _ => Ok(()),
    }
}

fn filter(options: &Options, history: &History) -> Result<Filter, Failure> {
    let tool = match options.tool.as_deref() {
        None => None,
        Some(name) => Some(history.tool_named(name).ok_or_else(|| {
            let known: Vec<&str> = history.tools.iter().map(|t| &**t).collect();
            Failure::Runtime(format!(
                "no rebuilds recorded by {name:?}; known tools: {}",
                known.join(", ")
            ))
        })?),
    };
    Ok(Filter {
        tool,
        period: options.period,
        until: options.until,
        include_failed: options.include_failed,
        query: Query::parse(&options.query),
    })
}

fn style(options: &Options) -> report::Style {
    let stdout = io::stdout();
    let color = match options.color {
        Color::Always => true,
        Color::Never => false,
        Color::Auto => stdout.is_terminal() && std::env::var_os("NO_COLOR").is_none(),
    };
    // Asked only of a terminal: without one, crossterm falls back to
    // running `tput`, which costs more than the whole report.
    let width = stdout
        .is_terminal()
        .then(crossterm::terminal::size)
        .and_then(Result::ok)
        .map(|(columns, _)| usize::from(columns))
        .or_else(|| std::env::var("COLUMNS").ok()?.parse().ok())
        .unwrap_or(100);
    report::Style { color, width }
}

/// Reads the run logs beside the history; the report waits for them.
fn read_logs(path: &Path, history: &History) -> Facts {
    let dir = path.parent().unwrap_or(Path::new(".")).to_owned();
    let wanted = history.rebuilds.iter().map(|r| r.started).collect();
    let mut facts = Facts::default();
    for update in Enricher::spawn(dir, wanted).wait() {
        if let Update::Facts(batch) = update {
            for (started, found) in batch {
                facts.insert(started, found);
            }
        }
    }
    facts.derive(history);
    facts
}

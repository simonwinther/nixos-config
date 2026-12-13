use build_times::{
    analysis::Filter,
    app::App,
    cli::{self, Color, Command, Mode},
    history::History,
    report, tui,
};
use std::{
    io::{self, IsTerminal, Write},
    process::ExitCode,
};

fn main() -> ExitCode {
    match run() {
        Ok(code) => code,
        Err(message) => {
            eprintln!("build-times: {message}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<ExitCode, String> {
    let options = match cli::parse(std::env::args_os().skip(1)) {
        Ok(Command::Run(options)) => options,
        Ok(Command::Help) => {
            println!("{}", cli::USAGE);
            return Ok(ExitCode::SUCCESS);
        }
        Ok(Command::Version) => {
            println!("build-times {}", env!("CARGO_PKG_VERSION"));
            return Ok(ExitCode::SUCCESS);
        }
        Err(message) => {
            eprintln!("build-times: {message}\n\n{}", cli::USAGE);
            return Ok(ExitCode::from(2));
        }
    };
    let path = options
        .path
        .or_else(cli::default_path)
        .ok_or("no TIMES.csv given and neither XDG_STATE_HOME nor HOME is set")?;
    let history = match History::load(&path) {
        Ok(history) => history,
        Err(error) if error.kind() == io::ErrorKind::NotFound => History::default(),
        Err(error) => return Err(format!("{}: {error}", path.display())),
    };
    if history.successful_builds() == 0 {
        eprintln!("No successful timed builds yet: {}", path.display());
        return Ok(ExitCode::FAILURE);
    }
    let tool = match options.tool.as_deref() {
        None => None,
        Some(name) => Some(history.tool_named(name).ok_or_else(|| {
            let known: Vec<&str> = history.tools.iter().map(|t| &**t).collect();
            format!(
                "no rebuilds recorded by {name:?}; known tools: {}",
                known.join(", ")
            )
        })?),
    };
    let filter = Filter {
        tool,
        period: options.period,
        include_failed: options.include_failed,
    };
    let interactive = match options.mode {
        Mode::Interactive => true,
        Mode::Report => false,
        Mode::Auto => io::stdin().is_terminal() && io::stdout().is_terminal(),
    };
    if interactive {
        tui::run(App::new(path, history, filter)).map_err(|e| format!("terminal: {e}"))?;
        return Ok(ExitCode::SUCCESS);
    }
    let stdout = io::stdout();
    let color = match options.color {
        Color::Always => true,
        Color::Never => false,
        Color::Auto => stdout.is_terminal() && std::env::var_os("NO_COLOR").is_none(),
    };
    let width = crossterm::terminal::size()
        .ok()
        .filter(|_| stdout.is_terminal())
        .map(|(columns, _)| usize::from(columns))
        .or_else(|| std::env::var("COLUMNS").ok()?.parse().ok())
        .unwrap_or(100);
    let mut text = report::render(
        &history,
        &filter,
        &report::Style { color, width },
        chrono::Utc::now().timestamp(),
    );
    text.push_str(&format!("Data: {}\n", path.display()));
    let mut out = stdout.lock();
    match out.write_all(text.as_bytes()).and_then(|()| out.flush()) {
        // A closed pipe (`| head`) is not an error worth reporting.
        Err(error) if error.kind() != io::ErrorKind::BrokenPipe => Err(error.to_string()),
        _ => Ok(ExitCode::SUCCESS),
    }
}

//! `infamous-audio`: command line interface of the Rust rewrite and its first composition root.
//! It wires the logging adapter into the application and exposes the diagnostics commands.

// A command line tool prints its results.
#![allow(clippy::print_stdout)]

mod render;

use std::path::PathBuf;
use std::process::ExitCode;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use anyhow::{Context, bail};
use clap::{Args, Parser, Subcommand};
use infamous_adapter_logging::{
    FileLogStore, LoggingConfig, LoggingStatus, OtelMetrics, StaticFields, TelemetrySettings, build,
};
use infamous_application::{
    Application, Clock, Command, DiagnosticsHandler, Event, LogLevel, LogQuery, LogSettings,
    MetricsMiddleware, Pipeline, TracingMiddleware,
};

#[derive(Parser)]
#[command(name = "infamous-audio", version, about = "infamous-audio (Rust)")]
struct Cli {
    /// Log directory (absolute). Default: the platform log directory.
    #[arg(long, global = true)]
    log_dir: Option<PathBuf>,
    /// Minimum log level: trace, debug, info, warn, error.
    #[arg(long, global = true, value_parser = parse_level)]
    log_level: Option<LogLevel>,
    /// Export traces, metrics and logs over OTLP/HTTP to this endpoint.
    #[arg(long, global = true)]
    otel_endpoint: Option<String>,
    #[command(subcommand)]
    command: TopLevel,
}

#[derive(Subcommand)]
enum TopLevel {
    /// Inspect logs and log settings.
    #[command(subcommand)]
    Logs(LogsCommand),
}

#[derive(Subcommand)]
enum LogsCommand {
    /// Show stored log records, oldest first.
    Query(QueryArgs),
    /// Show the effective log settings.
    Settings,
}

#[derive(Args)]
struct QueryArgs {
    /// Only records from the last N minutes.
    #[arg(long)]
    since_minutes: Option<u64>,
    /// Only records at or above this level.
    #[arg(long, value_parser = parse_level)]
    level: Option<LogLevel>,
    /// Only records whose target starts with this prefix.
    #[arg(long)]
    target: Option<String>,
    /// Only records whose message contains this text.
    #[arg(long)]
    text: Option<String>,
    /// Only records of this command id.
    #[arg(long)]
    command_id: Option<u64>,
    /// Only records of this process run (see the session shown in the output).
    #[arg(long, value_name = "ID")]
    session: Option<String>,
    /// Maximum number of records (newest win).
    #[arg(long, default_value_t = LogQuery::DEFAULT_LIMIT)]
    limit: usize,
    /// One JSON object per line.
    #[arg(long)]
    json: bool,
}

fn parse_level(text: &str) -> Result<LogLevel, String> {
    LogLevel::parse(text).ok_or_else(|| format!("unknown level {text:?}"))
}

/// Wall-clock based monotonic clock for metrics.
struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> Instant {
        Instant::now()
    }
}

/// Platform log directory from the spec (section 3), computed from environment values.
fn log_dir_from(
    os: &str,
    home: Option<&str>,
    xdg_state_home: Option<&str>,
) -> anyhow::Result<PathBuf> {
    let home = || {
        home.filter(|h| !h.is_empty())
            .map(PathBuf::from)
            .context("cannot determine the home directory (HOME is not set)")
    };
    if os == "macos" {
        return Ok(home()?.join("Library/Logs/infamous-audio"));
    }
    let state = match xdg_state_home
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
    {
        Some(dir) => dir,
        None => home()?.join(".local/state"),
    };
    Ok(state.join("infamous-audio/logs"))
}

/// Platform log directory for the current process.
fn default_log_dir() -> anyhow::Result<PathBuf> {
    let home = std::env::var("HOME").ok();
    let xdg = std::env::var("XDG_STATE_HOME").ok();
    log_dir_from(std::env::consts::OS, home.as_deref(), xdg.as_deref())
}

fn main() -> ExitCode {
    match run(Cli::parse()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("error: {error:#}");
            ExitCode::FAILURE
        }
    }
}

fn run(cli: Cli) -> anyhow::Result<()> {
    let directory = match cli.log_dir {
        Some(dir) => dir,
        None => default_log_dir()?,
    };
    let mut settings = LogSettings::with_directory(directory);
    if let Some(level) = cli.log_level {
        settings.level = level;
    }
    let telemetry = match cli.otel_endpoint {
        Some(endpoint) => TelemetrySettings {
            enabled: true,
            endpoint,
            ..TelemetrySettings::default()
        },
        None => TelemetrySettings::default(),
    };
    let fields = StaticFields::new(uuid::Uuid::new_v4().to_string(), env!("CARGO_PKG_VERSION"));
    let config = LoggingConfig::new(settings, fields).with_telemetry(telemetry);
    let (dispatch, runtime) = build(&config)?;
    tracing::dispatcher::set_global_default(dispatch).context("cannot install the logger")?;
    let status = runtime.status();
    if let LoggingStatus::Degraded { reason } = &status {
        eprintln!("note: cannot write log files ({reason}); logging to stderr");
    }

    let pipeline = Pipeline::new(DiagnosticsHandler::new(runtime.clone(), FileLogStore))
        .with(TracingMiddleware::new(SystemClock))
        .with(MetricsMiddleware::new(
            OtelMetrics::new(runtime.meter()),
            SystemClock,
        ));
    let mut app = Application::new(pipeline);
    let result = match cli.command {
        TopLevel::Logs(LogsCommand::Query(args)) => query(&mut app, args),
        TopLevel::Logs(LogsCommand::Settings) => show_settings(&mut app, &status),
    };
    runtime.shutdown();
    result
}

fn query(app: &mut Application, args: QueryArgs) -> anyhow::Result<()> {
    let since_unix_ms = match args.since_minutes {
        Some(minutes) => {
            let now = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .context("system clock before 1970")?;
            let now_ms = i64::try_from(now.as_millis()).context("system clock out of range")?;
            let minutes_ms = i64::try_from(minutes.saturating_mul(60_000))
                .context("--since-minutes too large")?;
            Some(now_ms.saturating_sub(minutes_ms))
        }
        None => None,
    };
    let query = LogQuery {
        since_unix_ms,
        min_level: args.level,
        target_prefix: args.target,
        text: args.text,
        command_id: args.command_id,
        session_id: args.session,
        limit: args.limit,
    };
    for event in app.execute(Command::QueryLogs(query))? {
        if let Event::LogsQueried(result) = event {
            for record in &result.records {
                println!(
                    "{}",
                    if args.json {
                        render::json(record)
                    } else {
                        render::human(record)
                    }
                );
            }
            if result.skipped_lines > 0 {
                eprintln!(
                    "note: skipped {} unreadable log lines",
                    result.skipped_lines
                );
            }
            if result.truncated {
                eprintln!("note: more records matched; raise --limit to see older ones");
            }
        }
    }
    Ok(())
}

fn show_settings(app: &mut Application, status: &LoggingStatus) -> anyhow::Result<()> {
    for event in app.execute(Command::GetLogSettings)? {
        if let Event::LogSettingsReported(s) = event {
            println!("enabled: {}", s.enabled);
            println!("level: {}", s.level);
            for (module, level) in &s.module_levels {
                println!("module {module}: {level}");
            }
            println!("directory: {}", s.directory.display());
            println!("retention_days: {}", s.retention_days);
            match status {
                LoggingStatus::Writing(dir) => println!("status: writing to {}", dir.display()),
                LoggingStatus::Degraded { reason } => println!("status: degraded ({reason})"),
            }
            return Ok(());
        }
    }
    bail!("the application reported no settings")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn linux_uses_xdg_state_home_when_absolute() {
        let dir = log_dir_from("linux", Some("/home/u"), Some("/state")).unwrap();
        assert_eq!(dir, PathBuf::from("/state/infamous-audio/logs"));
    }

    #[test]
    fn linux_falls_back_to_home_local_state() {
        let expected = PathBuf::from("/home/u/.local/state/infamous-audio/logs");
        assert_eq!(
            log_dir_from("linux", Some("/home/u"), None).unwrap(),
            expected
        );
        // Relative XDG values are ignored, per the XDG Base Directory spec.
        assert_eq!(
            log_dir_from("linux", Some("/home/u"), Some("relative/dir")).unwrap(),
            expected
        );
    }

    #[test]
    fn macos_uses_library_logs() {
        let dir = log_dir_from("macos", Some("/Users/u"), Some("/state")).unwrap();
        assert_eq!(dir, PathBuf::from("/Users/u/Library/Logs/infamous-audio"));
    }

    #[test]
    fn missing_home_is_an_error() {
        assert!(log_dir_from("linux", None, None).is_err());
        assert!(log_dir_from("macos", Some(""), None).is_err());
    }
}

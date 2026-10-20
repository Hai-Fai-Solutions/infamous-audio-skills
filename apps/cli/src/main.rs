//! `infamous-audio`: command line interface of the Rust rewrite and its first composition root.
//! It wires the logging adapter into the application and exposes the diagnostics commands.
//!
//! Most subcommands print their results, so they carry `#[allow(clippy::print_stdout)]`.
//! The `mcp` subcommand does **not**: it speaks a protocol on stdout, and nothing else may
//! be written there. The lint is therefore allowed per function and not for the crate, so
//! a `println!` in the `mcp` path fails the build.

mod render;

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use anyhow::{Context, bail};
use clap::{Args, Parser, Subcommand};
use infamous_adapter_logging::{
    FileLogStore, LoggingConfig, LoggingStatus, OtelMetrics, StaticFields, TelemetrySettings, build,
};
use infamous_adapter_plugins::{
    CatalogConfig, FolderCatalog, MANIFEST_FILE, PluginDirs, ProcessScanner,
};
use infamous_application::{
    AppError, Application, Clock, Command, CommandHandler, CommandId, DiagnosticsHandler, Event,
    LogLevel, LogQuery, LogSettings, MetricsMiddleware, Pipeline, PluginHandler, PluginInfo,
    PluginStatus, RouterHandler, TracingMiddleware,
};
use infamous_domain::PluginId;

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
    /// Folder holding the first-party `.clap` bundles and their manifest.
    #[arg(long, global = true)]
    bundled_plugins: Option<PathBuf>,
    /// The scan helper to run (default: `infamous-plugin-scan` next to this executable).
    #[arg(long, global = true)]
    scan_helper: Option<PathBuf>,
    /// Also list and load third-party plugins from the system folders (experimental).
    #[arg(long, global = true)]
    allow_third_party: bool,
    #[command(subcommand)]
    command: TopLevel,
}

#[derive(Subcommand)]
enum TopLevel {
    /// Inspect logs and log settings.
    #[command(subcommand)]
    Logs(LogsCommand),
    /// List and manage the CLAP plugin catalog.
    #[command(subcommand)]
    Plugin(PluginCommand),
    /// Serve the diagnostics MCP server over stdio.
    Mcp(McpArgs),
}

/// The arguments of the `mcp` subcommand.
#[derive(Args)]
struct McpArgs {
    /// The status file the running application writes.
    #[arg(long)]
    status_file: Option<PathBuf>,
}

#[derive(Subcommand)]
enum LogsCommand {
    /// Show stored log records, oldest first.
    Query(QueryArgs),
    /// Show the effective log settings.
    Settings,
}

#[derive(Subcommand)]
enum PluginCommand {
    /// List every known plugin with its status.
    List,
    /// Scan the plugin folders again and list what they hold.
    Scan,
    /// Install an available plugin into the app-managed folder.
    Install {
        /// CLAP id of the plugin, for example `com.hai-fai.infamous.compressor`.
        id: String,
    },
    /// Remove an installed plugin.
    Uninstall {
        /// CLAP id of the plugin.
        id: String,
    },
    /// Enable an installed plugin.
    Enable {
        /// CLAP id of the plugin.
        id: String,
        /// Confirm a plugin that was loaded when the application last crashed.
        #[arg(long)]
        yes: bool,
    },
    /// Disable an installed plugin.
    Disable {
        /// CLAP id of the plugin.
        id: String,
    },
}

impl PluginCommand {
    /// True for the subcommands that manage the catalog: only they open it mutably (and
    /// thereby recover the crash ledger). `list` and `scan` merely look, so they get the
    /// read-only catalog and can run beside the running application without wiping its
    /// `active` list or disarming the crash-confirmation gate (final review Fix 2).
    fn manages_catalog(&self) -> bool {
        matches!(
            self,
            Self::Install { .. }
                | Self::Uninstall { .. }
                | Self::Enable { .. }
                | Self::Disable { .. }
        )
    }

    /// The application command this subcommand asks for.
    fn to_command(&self) -> Command {
        match self {
            Self::List => Command::ListPlugins,
            Self::Scan => Command::RescanPlugins,
            Self::Install { id } => Command::InstallPlugin(PluginId(id.clone())),
            Self::Uninstall { id } => Command::UninstallPlugin(PluginId(id.clone())),
            Self::Enable { id, .. } => Command::SetPluginEnabled {
                id: PluginId(id.clone()),
                enabled: true,
            },
            Self::Disable { id } => Command::SetPluginEnabled {
                id: PluginId(id.clone()),
                enabled: false,
            },
        }
    }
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

/// Monotonic clock for durations.
struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> Instant {
        Instant::now()
    }
}

/// The CLI has no audio engine; an engine command fails here with a typed error.
struct NoEngine;

impl CommandHandler for NoEngine {
    fn handle(&mut self, _id: CommandId, command: &Command) -> Result<Vec<Event>, AppError> {
        Err(AppError::Port {
            port: "AudioEngine",
            message: format!("this binary has no audio engine: {}", command.kind()),
        })
    }
}

/// The CLI has no settings storage yet (the `settings.toml` adapter arrives with the desktop
/// app); a settings command fails here with a typed error.
struct NoSettings;

impl CommandHandler for NoSettings {
    fn handle(&mut self, _id: CommandId, command: &Command) -> Result<Vec<Event>, AppError> {
        Err(AppError::Port {
            port: "SettingsRepository",
            message: format!("this binary has no settings storage: {}", command.kind()),
        })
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

/// Where the running application writes its status snapshot.
///
/// The application and the diagnostics server must agree on the path, so it is derived from
/// the platform's state directory: `$XDG_STATE_HOME` (or `~/.local/state`) on Linux and
/// `~/Library/Application Support` on macOS.
fn status_file_path(os: &str, home: &str, xdg_state_home: Option<&str>) -> anyhow::Result<PathBuf> {
    let home = Path::new(home);
    if home.as_os_str().is_empty() {
        bail!("cannot determine the home directory (HOME is not set)");
    }
    if os == "macos" {
        return Ok(home.join("Library/Application Support/infamous-audio/status.json"));
    }
    if os == "linux" {
        let state = match xdg_state_home
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
        {
            Some(dir) => dir,
            None => home.join(".local/state"),
        };
        return Ok(state.join("infamous-audio/status.json"));
    }
    bail!("the state directory is not known on {os}; pass --status-file")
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

/// Where the CLI finds the first-party bundles and the scan helper (review finding M8).
///
/// The contract, shared with the desktop app: the helper is `<exe_dir>/infamous-plugin-scan`;
/// the bundles are in `<exe_dir>/plugins/`, or, the layout `cargo xtask dist` leaves in
/// `target/<profile>/`, in `<exe_dir>` itself when that holds a `manifest.json`. An explicit
/// `--bundled-plugins` folder beats both.
struct PluginLayout {
    bundled_dir: PathBuf,
    helper: PathBuf,
}

/// The file name of the scan helper on this platform.
fn helper_file_name() -> String {
    format!("infamous-plugin-scan{}", std::env::consts::EXE_SUFFIX)
}

fn resolve_layout(exe_dir: &Path, bundled_override: Option<&Path>) -> PluginLayout {
    let shipped = exe_dir.join("plugins");
    let bundled_dir = match bundled_override {
        Some(dir) => dir.to_path_buf(),
        None if shipped.is_dir() => shipped,
        None if exe_dir.join(MANIFEST_FILE).is_file() => exe_dir.to_path_buf(),
        None => shipped,
    };
    PluginLayout {
        bundled_dir,
        helper: exe_dir.join(helper_file_name()),
    }
}

/// The plugin commands scan bundles through the helper process; without it every bundle would
/// be listed as broken, which hides the actual problem.
fn ensure_helper(layout: &PluginLayout) -> anyhow::Result<()> {
    if layout.helper.is_file() {
        return Ok(());
    }
    bail!(
        "the plugin scan helper is missing: {} does not exist. Build it next to the CLI with \
         `cargo xtask dist` (or `cargo build -p infamous-adapter-engine --bin infamous-plugin-scan`).",
        layout.helper.display()
    )
}

/// Where the catalog looks. Only the `plugin` commands read the plugin folders, so only they need
/// a home directory; the `logs` commands get the inert read-only catalog, which is never asked
/// anything, and therefore empty folders.
fn catalog_config(
    command: &TopLevel,
    bundled_dir: PathBuf,
    allow_third_party: bool,
) -> anyhow::Result<CatalogConfig> {
    let dirs = match command {
        TopLevel::Plugin(_) => plugin_dirs()?,
        // The MCP server may be given its status file explicitly, so a missing home
        // directory must not stop it: without one there are no plugin folders to look
        // in, and the catalog lists nothing. The other tools still work.
        TopLevel::Mcp(_) => match plugin_dirs() {
            Ok(dirs) => dirs,
            Err(reason) => {
                eprintln!("note: no plugin catalogue ({reason}); the plugin tools list nothing");
                empty_plugin_dirs()
            }
        },
        TopLevel::Logs(_) => empty_plugin_dirs(),
    };
    Ok(CatalogConfig {
        bundled_dir,
        dirs,
        allow_third_party,
    })
}

/// The plugin folders of this platform, or why they are not known.
fn plugin_dirs() -> anyhow::Result<PluginDirs> {
    let home = std::env::var("HOME")
        .ok()
        .filter(|value| !value.is_empty())
        .context("cannot determine the home directory (HOME is not set)")?;
    Ok(PluginDirs::for_os(
        std::env::consts::OS,
        Path::new(&home),
        std::env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .as_deref(),
        std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .as_deref(),
    )?)
}

/// Plugin folders that hold nothing: the catalogue then lists nothing and reads no state.
fn empty_plugin_dirs() -> PluginDirs {
    PluginDirs {
        managed: PathBuf::new(),
        state_file: PathBuf::new(),
        third_party: Vec::new(),
    }
}

fn run(mut cli: Cli) -> anyhow::Result<()> {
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

    let exe_dir = std::env::current_exe()
        .context("cannot determine where this executable lives")?
        .parent()
        .map(Path::to_path_buf)
        .context("the executable path has no parent directory")?;
    // Only a *managing* plugin subcommand (install, uninstall, enable, disable) opens the
    // mutable catalog, which recovers the crash ledger and writes the state file. `plugin
    // list` and `plugin scan` open the read-only scanning catalog: they see the real
    // entries but never recover or rewrite the ledger, so they can run beside the running
    // application without wiping its crash list (review finding M5, final review Fix 2).
    // Every other command gets the inert read-only view, which neither touches the ledger
    // nor spawns a scan helper.
    let mut layout = resolve_layout(&exe_dir, cli.bundled_plugins.as_deref());
    if let Some(helper) = cli.scan_helper.take() {
        layout.helper = helper;
    }
    let catalog_config = catalog_config(
        &cli.command,
        layout.bundled_dir.clone(),
        cli.allow_third_party,
    )?;
    if matches!(cli.command, TopLevel::Plugin(_)) {
        ensure_helper(&layout)?;
    }
    let scanner = Box::new(ProcessScanner::new(layout.helper.clone()));
    let catalog = match &cli.command {
        TopLevel::Plugin(command) if command.manages_catalog() => {
            FolderCatalog::open(catalog_config, scanner)?
        }
        // The MCP server lists the plugins with their real status, like `plugin list`, but it
        // never touches the crash ledger of a running application.
        TopLevel::Plugin(_) | TopLevel::Mcp(_) => {
            FolderCatalog::open_read_only_scanning(catalog_config, scanner)
        }
        TopLevel::Logs(_) => FolderCatalog::open_read_only(catalog_config, scanner),
    };
    let pipeline = Pipeline::new(RouterHandler::new(
        DiagnosticsHandler::new(runtime.clone(), FileLogStore),
        NoEngine,
        PluginHandler::new(catalog),
        NoSettings,
    ))
    .with(TracingMiddleware::new(SystemClock))
    .with(MetricsMiddleware::new(
        OtelMetrics::new(runtime.meter()),
        SystemClock,
    ));
    let mut app = Application::new(pipeline);
    let result = match cli.command {
        TopLevel::Logs(LogsCommand::Query(args)) => query(&mut app, args),
        TopLevel::Logs(LogsCommand::Settings) => show_settings(&mut app, &status),
        TopLevel::Plugin(command) => plugins(&mut app, command),
        TopLevel::Mcp(args) => serve_mcp(&mut app, args),
    };
    runtime.shutdown();
    result
}

/// Serves the diagnostics MCP server over stdio until the client disconnects.
///
/// The protocol runs on a worker thread with its own current-thread runtime, because the
/// SDK is async and the application is not `Send`: the worker only speaks the protocol and
/// every tool call travels to this thread, which owns the application and runs it.
fn serve_mcp(app: &mut Application, args: McpArgs) -> anyhow::Result<()> {
    let status = match args.status_file {
        Some(path) => path,
        None => {
            let home = std::env::var("HOME").context("HOME is not set")?;
            status_file_path(
                std::env::consts::OS,
                &home,
                std::env::var("XDG_STATE_HOME").ok().as_deref(),
            )?
        }
    };
    let tools = infamous_adapter_mcp::ToolSet::new(status);
    let listed = tools.list();
    let (bridge, requests) = infamous_adapter_mcp::ToolBridge::channel();
    let worker = std::thread::Builder::new()
        .name("mcp-stdio".into())
        .spawn(move || {
            infamous_adapter_mcp::run_stdio(
                listed,
                bridge,
                "infamous-audio",
                env!("CARGO_PKG_VERSION"),
            )
        })
        .context("cannot start the MCP worker thread")?;
    let now = || {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
    };
    // The main thread owns the application and answers the tool calls until the client
    // leaves; nothing in this arm may write to stdout but the protocol itself.
    infamous_adapter_mcp::serve_requests(&tools, requests, &now, &mut |command| {
        app.execute(command)
    });
    worker
        .join()
        .map_err(|_| anyhow::anyhow!("the MCP worker panicked"))?
        .context("the MCP connection failed")?;
    Ok(())
}

/// The `logs query` subcommand: it prints the records it found.
#[allow(clippy::print_stdout)]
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

/// The `logs settings` subcommand: it prints the effective settings.
#[allow(clippy::print_stdout)]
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

/// The `plugin` subcommands: they print what they did.
#[allow(clippy::print_stdout)]
fn plugins(app: &mut Application, command: PluginCommand) -> anyhow::Result<()> {
    if let PluginCommand::Enable { id, yes: false } = &command {
        refuse_unconfirmed_suspect(app, id)?;
    }
    for event in app.execute(command.to_command())? {
        match event {
            Event::PluginsListed(list) | Event::PluginsRescanned(list) => {
                for plugin in list {
                    println!("{}", plugin_line(&plugin));
                }
            }
            Event::PluginInstalled(id) => println!("installed {}", id.0),
            Event::PluginUninstalled(id) => println!("uninstalled {}", id.0),
            Event::PluginEnabledChanged { id, enabled } => {
                println!("{} {}", if enabled { "enabled" } else { "disabled" }, id.0)
            }
            other => bail!("the application reported {other:?}"),
        }
    }
    Ok(())
}

/// Enabling a crash suspect is the confirmation that it may load again (the catalog's contract),
/// so it must be asked for explicitly with `--yes`.
fn refuse_unconfirmed_suspect(app: &mut Application, id: &str) -> anyhow::Result<()> {
    for event in app.execute(Command::ListPlugins)? {
        if let Event::PluginsListed(list) = event
            && let Some(plugin) = list.iter().find(|plugin| plugin.id.0 == id)
            && plugin.status == PluginStatus::NeedsConfirmation
        {
            bail!(
                "{id} was loaded when the application last crashed. Enabling it loads it again. \
                 If you are sure, run `infamous-audio plugin enable {id} --yes`."
            );
        }
    }
    Ok(())
}

/// One line of `plugin list`.
fn plugin_line(plugin: &PluginInfo) -> String {
    let mut line = format!(
        "{}  {}  {} {}",
        plugin.id.0,
        status_text(&plugin.status),
        plugin.name,
        plugin.version
    );
    if let Some(newer) = &plugin.update_available {
        line.push_str(&format!(
            "  (update to {newer}: infamous-audio plugin install {})",
            plugin.id.0
        ));
    }
    line
}

/// One word (plus a reason) for a catalog status.
fn status_text(status: &PluginStatus) -> String {
    match status {
        PluginStatus::Available => "available".to_owned(),
        PluginStatus::Disabled => "disabled".to_owned(),
        PluginStatus::Enabled => "enabled".to_owned(),
        PluginStatus::Broken { reason } => format!("broken: {reason}"),
        PluginStatus::NeedsConfirmation => "needs-confirmation".to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_available_update_is_shown_in_the_plugin_list() {
        let mut plugin = PluginInfo {
            id: PluginId("com.example.a".into()),
            name: "A".into(),
            vendor: String::new(),
            version: "1.0.0".into(),
            description: None,
            features: Vec::new(),
            origin: infamous_application::PluginOrigin::FirstParty,
            status: PluginStatus::Enabled,
            update_available: None,
        };
        assert_eq!(plugin_line(&plugin), "com.example.a  enabled  A 1.0.0");
        plugin.update_available = Some("1.1.0".into());
        assert_eq!(
            plugin_line(&plugin),
            "com.example.a  enabled  A 1.0.0  (update to 1.1.0: infamous-audio plugin install com.example.a)"
        );
    }

    #[test]
    fn the_shipped_layout_keeps_the_bundles_in_a_plugins_folder() {
        let exe_dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(exe_dir.path().join("plugins")).unwrap();
        let layout = resolve_layout(exe_dir.path(), None);
        assert_eq!(layout.bundled_dir, exe_dir.path().join("plugins"));
        assert_eq!(layout.helper, exe_dir.path().join(helper_file_name()));
    }

    /// `cargo xtask dist` leaves bundles and `manifest.json` next to the binaries.
    #[test]
    fn the_cargo_layout_uses_the_executable_folder_when_it_holds_a_manifest() {
        let exe_dir = tempfile::tempdir().unwrap();
        std::fs::write(exe_dir.path().join(MANIFEST_FILE), b"{}").unwrap();
        let layout = resolve_layout(exe_dir.path(), None);
        assert_eq!(layout.bundled_dir, exe_dir.path());
    }

    #[test]
    fn a_plugins_folder_wins_over_a_manifest_next_to_the_binary() {
        let exe_dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(exe_dir.path().join("plugins")).unwrap();
        std::fs::write(exe_dir.path().join(MANIFEST_FILE), b"{}").unwrap();
        assert_eq!(
            resolve_layout(exe_dir.path(), None).bundled_dir,
            exe_dir.path().join("plugins")
        );
    }

    #[test]
    fn an_explicit_folder_beats_every_guess() {
        let exe_dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(exe_dir.path().join("plugins")).unwrap();
        let layout = resolve_layout(exe_dir.path(), Some(Path::new("/opt/plugins")));
        assert_eq!(layout.bundled_dir, PathBuf::from("/opt/plugins"));
    }

    #[test]
    fn nothing_found_defaults_to_the_plugins_folder_and_lists_nothing() {
        let exe_dir = tempfile::tempdir().unwrap();
        assert_eq!(
            resolve_layout(exe_dir.path(), None).bundled_dir,
            exe_dir.path().join("plugins")
        );
    }

    /// Review finding M8: without the helper every plugin used to show up as broken.
    #[test]
    fn a_missing_helper_is_explained_with_the_command_that_builds_it() {
        let exe_dir = tempfile::tempdir().unwrap();
        let layout = resolve_layout(exe_dir.path(), None);
        let error = ensure_helper(&layout).unwrap_err().to_string();
        assert!(error.contains(&helper_file_name()), "{error}");
        assert!(error.contains("cargo xtask dist"), "{error}");

        std::fs::write(&layout.helper, b"").unwrap();
        assert!(ensure_helper(&layout).is_ok());
    }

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

    #[test]
    fn linux_puts_the_status_file_in_the_state_directory() {
        assert_eq!(
            status_file_path("linux", "/home/u", Some("/state")).unwrap(),
            PathBuf::from("/state/infamous-audio/status.json")
        );
        assert_eq!(
            status_file_path("linux", "/home/u", None).unwrap(),
            PathBuf::from("/home/u/.local/state/infamous-audio/status.json")
        );
        // Relative XDG values are ignored, per the XDG Base Directory spec.
        assert_eq!(
            status_file_path("linux", "/home/u", Some("relative/dir")).unwrap(),
            PathBuf::from("/home/u/.local/state/infamous-audio/status.json")
        );
    }

    #[test]
    fn macos_puts_the_status_file_in_application_support() {
        assert_eq!(
            status_file_path("macos", "/Users/u", Some("/state")).unwrap(),
            PathBuf::from("/Users/u/Library/Application Support/infamous-audio/status.json")
        );
    }

    #[test]
    fn a_missing_home_or_an_unknown_platform_is_an_error() {
        assert!(status_file_path("linux", "", None).is_err());
        assert!(status_file_path("windows", "C:\\Users\\u", None).is_err());
    }

    #[test]
    fn the_mcp_subcommand_takes_a_status_file() {
        let cli = Cli::try_parse_from(["infamous-audio", "mcp", "--status-file", "/tmp/s.json"])
            .expect("the command line parses");
        match cli.command {
            TopLevel::Mcp(args) => assert_eq!(args.status_file, Some(PathBuf::from("/tmp/s.json"))),
            _ => panic!("expected the mcp subcommand"),
        }
    }

    fn plugin_command(args: &[&str]) -> Command {
        let line = std::iter::once("infamous-audio")
            .chain(std::iter::once("plugin"))
            .chain(args.iter().copied());
        let cli = Cli::try_parse_from(line).expect("the command line parses");
        match cli.command {
            TopLevel::Plugin(command) => command.to_command(),
            TopLevel::Logs(_) | TopLevel::Mcp(_) => {
                panic!("expected the plugin subcommand")
            }
        }
    }

    #[test]
    fn the_plugin_subcommands_build_the_right_commands() {
        let id = PluginId("com.example.a".into());
        assert_eq!(plugin_command(&["list"]), Command::ListPlugins);
        assert_eq!(plugin_command(&["scan"]), Command::RescanPlugins);
        assert_eq!(
            plugin_command(&["install", "com.example.a"]),
            Command::InstallPlugin(id.clone())
        );
        assert_eq!(
            plugin_command(&["uninstall", "com.example.a"]),
            Command::UninstallPlugin(id.clone())
        );
        assert_eq!(
            plugin_command(&["enable", "com.example.a"]),
            Command::SetPluginEnabled {
                id: id.clone(),
                enabled: true,
            }
        );
        assert_eq!(
            plugin_command(&["disable", "com.example.a"]),
            Command::SetPluginEnabled { id, enabled: false }
        );
    }

    #[test]
    fn enable_takes_an_optional_yes_flag() {
        let parse = |args: &[&str]| {
            let line = ["infamous-audio", "plugin"]
                .into_iter()
                .chain(args.iter().copied());
            match Cli::try_parse_from(line)
                .expect("the command line parses")
                .command
            {
                TopLevel::Plugin(command) => command,
                TopLevel::Logs(_) | TopLevel::Mcp(_) => {
                    panic!("expected the plugin subcommand")
                }
            }
        };
        assert!(matches!(
            parse(&["enable", "a"]),
            PluginCommand::Enable { yes: false, .. }
        ));
        assert!(matches!(
            parse(&["enable", "a", "--yes"]),
            PluginCommand::Enable { yes: true, .. }
        ));
    }
}

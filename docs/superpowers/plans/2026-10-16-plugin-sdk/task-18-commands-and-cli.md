# Task 18 — plugin commands and the CLI subcommands

> This is Task 18 of the plugin SDK plan. Tasks run test-first, in order. Global constraints,
> review focus and the file structure live in [`shared-constraints.md`](shared-constraints.md);
> the task index is [`README.md`](README.md).

### Task 18: plugin commands and the CLI subcommands

Fixes review finding **P3** (High): `PluginCatalog`, `PluginLocator` and `PluginStatus` are defined
and exported from `crates/application`, but `Command`, `RouterHandler` and `Application` have no
plugin variants and `apps/cli` has no plugin subcommand, so install, uninstall, enable, disable and
rescan are reachable only from tests. `Application` itself needs no change — it dispatches whatever
`Command::target()` returns; only the command set, one new handler, the router's third arm and the
CLI are missing. Command payloads stay MCP-friendly: ids and plain data cross the boundary, no
adapter type appears in `command.rs`.

**Files:**
- Create: `crates/application/src/plugin_handler.rs`
- Modify: `crates/application/src/command.rs`, `crates/application/src/event.rs`,
  `crates/application/src/router.rs`, `crates/application/src/lib.rs`
- Modify: `apps/cli/src/main.rs`, `apps/cli/Cargo.toml`

**Interfaces:**
- Consumes (`crates/application`): `PluginCatalog::{list(&self) -> Vec<PluginInfo>,
  rescan(&self) -> Result<Vec<PluginInfo>, PortError>, install(&self, &PluginId) -> Result<()`,
  `uninstall(&self, &PluginId) -> Result<()>`, `set_enabled(&self, &PluginId, bool) -> Result<()>}`
  (`plugin_ports.rs`, all error arms `Result<_, PortError>`); `CommandHandler::handle(&mut self,
  CommandId, &Command) -> Result<Vec<Event>, AppError>` (`pipeline.rs`); `AppError::Port { port:
  &'static str, message: String }` (`error.rs`); the fakes `FakePluginCatalog::{with_plugins, calls,
  fail_with}` and `CatalogCall::{Rescan, Install, Uninstall, SetEnabled}` (`fakes.rs`).
- Consumes (`apps/cli`): `FolderCatalog::open(CatalogConfig, Box<dyn BundleScanner>) ->
  Result<FolderCatalog, PortError>`, `CatalogConfig { bundled_dir, dirs, allow_third_party }`,
  `PluginDirs::for_os(&str, &Path, Option<&Path>, Option<&Path>) -> PluginDirs`,
  `ProcessScanner::new(impl Into<PathBuf>) -> ProcessScanner` (all `infamous-adapter-plugins`).
- Produces (`infamous_application`):
  - `Command::{ListPlugins, RescanPlugins, InstallPlugin(PluginId), UninstallPlugin(PluginId),
    SetPluginEnabled { id: PluginId, enabled: bool }}` and `CommandTarget::Plugins`.
  - `Event::{PluginsListed(Vec<PluginInfo>), PluginsRescanned(Vec<PluginInfo>),
    PluginInstalled(PluginId), PluginUninstalled(PluginId), PluginEnabledChanged { id: PluginId,
    enabled: bool }}`.
  - `PluginHandler::new(catalog: C)` implementing `CommandHandler` for `C: PluginCatalog`;
    `RouterHandler::new(diagnostics, engine, plugins)` with three arms.
- Produces (`infamous-cli`): `infamous-audio plugin list|scan|install|uninstall|enable|disable`,
  plus the global flags `--bundled-plugins <DIR>` and `--allow-third-party`.

- [x] **Step 1: Write the failing tests**

Every test below references items this task does not define yet, so the step is red at compile
time; that is the red step for this task.

`crates/application/src/command.rs`: add `use infamous_domain::PluginId;` next to the existing
imports and append this test module:

```rust
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plugin_commands_have_stable_names_and_the_plugin_target() {
        let cases = [
            (Command::ListPlugins, "ListPlugins"),
            (Command::RescanPlugins, "RescanPlugins"),
            (
                Command::InstallPlugin(PluginId("com.example.a".into())),
                "InstallPlugin",
            ),
            (
                Command::UninstallPlugin(PluginId("com.example.a".into())),
                "UninstallPlugin",
            ),
            (
                Command::SetPluginEnabled {
                    id: PluginId("com.example.a".into()),
                    enabled: true,
                },
                "SetPluginEnabled",
            ),
        ];
        for (command, name) in cases {
            assert_eq!(command.kind(), name);
            assert_eq!(command.target(), CommandTarget::Plugins);
        }
    }
}
```

`crates/application/src/plugin_handler.rs` (new file): the module doc line plus the test module
below, and nothing else yet — Step 3 adds the handler above the tests:

```rust
//! Executes the plugin catalog commands against the `PluginCatalog` port.

#[cfg(test)]
mod tests {
    use super::*;
    use crate::command::CommandId;
    use crate::fakes::{CatalogCall, FakePluginCatalog};
    use crate::plugin_ports::{PluginInfo, PluginOrigin, PluginStatus};
    use infamous_domain::PluginId;

    fn info(id: &str, status: PluginStatus) -> PluginInfo {
        PluginInfo {
            id: PluginId(id.to_owned()),
            name: id.to_owned(),
            vendor: "vendor".into(),
            version: "1.0".into(),
            description: None,
            features: Vec::new(),
            origin: PluginOrigin::FirstParty,
            status,
        }
    }

    fn catalog() -> FakePluginCatalog {
        FakePluginCatalog::with_plugins(vec![
            info("com.example.new", PluginStatus::Available),
            info("com.example.on", PluginStatus::Enabled),
        ])
    }

    #[test]
    fn listing_and_rescanning_report_the_catalog_contents() {
        let fake = catalog();
        let probe = fake.clone();
        let mut handler = PluginHandler::new(fake);
        let listed = handler.handle(CommandId(1), &Command::ListPlugins).unwrap();
        assert!(matches!(
            listed.as_slice(),
            [Event::PluginsListed(plugins)] if plugins.len() == 2
        ));
        let rescanned = handler
            .handle(CommandId(2), &Command::RescanPlugins)
            .unwrap();
        assert!(matches!(
            rescanned.as_slice(),
            [Event::PluginsRescanned(plugins)] if plugins.len() == 2
        ));
        // `list` reads the port without recording; `rescan` reaches it.
        assert_eq!(probe.calls(), vec![CatalogCall::Rescan]);
    }

    #[test]
    fn install_enable_and_uninstall_reach_the_catalog_in_order() {
        let fake = catalog();
        let probe = fake.clone();
        let mut handler = PluginHandler::new(fake);
        let id = PluginId("com.example.new".into());
        handler
            .handle(CommandId(1), &Command::InstallPlugin(id.clone()))
            .unwrap();
        handler
            .handle(
                CommandId(2),
                &Command::SetPluginEnabled {
                    id: id.clone(),
                    enabled: true,
                },
            )
            .unwrap();
        handler
            .handle(CommandId(3), &Command::UninstallPlugin(id.clone()))
            .unwrap();
        assert_eq!(
            probe.calls(),
            vec![
                CatalogCall::Install(id.clone()),
                CatalogCall::SetEnabled(id.clone(), true),
                CatalogCall::Uninstall(id),
            ]
        );
    }

    #[test]
    fn a_catalog_failure_becomes_a_port_error_and_reports_nothing() {
        let fake = catalog();
        fake.fail_with("disk full");
        let mut handler = PluginHandler::new(fake);
        let error = handler
            .handle(CommandId(1), &Command::RescanPlugins)
            .unwrap_err();
        assert_eq!(
            error,
            AppError::Port {
                port: "PluginCatalog",
                message: "disk full".into(),
            }
        );
    }

    #[test]
    fn an_engine_command_is_not_accepted_by_the_plugin_handler() {
        let mut handler = PluginHandler::new(catalog());
        let error = handler.handle(CommandId(1), &Command::Play).unwrap_err();
        assert!(matches!(error, AppError::Port { port: "PluginHandler", .. }));
    }
}
```

`crates/application/src/router.rs`: extend the test module's imports with `FakePluginCatalog` and
`CatalogCall`, add `PluginHandler` to the `use crate::{...}` line, and append:

```rust
    #[test]
    fn plugin_commands_go_to_the_plugin_handler() {
        let catalog = FakePluginCatalog::default();
        let probe = catalog.clone();
        let mut router = RouterHandler::new(
            DiagnosticsHandler::new(
                FakeLogControl::new(LogSettings::with_directory(PathBuf::from("/logs"))),
                FakeLogStore::default(),
            ),
            EngineHandler::new(FakeEngine::new()),
            PluginHandler::new(catalog),
        );
        let events = router.handle(CommandId(3), &Command::RescanPlugins).unwrap();
        assert!(matches!(events.as_slice(), [Event::PluginsRescanned(_)]));
        assert_eq!(probe.calls(), vec![CatalogCall::Rescan]);
    }
```

`apps/cli/src/main.rs`: append to the existing `mod tests`:

```rust
    fn plugin_command(args: &[&str]) -> Command {
        let line = std::iter::once("infamous-audio")
            .chain(std::iter::once("plugin"))
            .chain(args.iter().copied());
        let cli = Cli::try_parse_from(line).expect("the command line parses");
        match cli.command {
            TopLevel::Plugin(command) => command.to_command(),
            TopLevel::Logs(_) => panic!("expected the plugin subcommand"),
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
            Command::SetPluginEnabled {
                id,
                enabled: false,
            }
        );
    }
```

- [x] **Step 2: Run to verify failure**

Run: `cargo test -p infamous-application && cargo test -p infamous-cli`
Expected: FAIL to compile; nothing runs. The first errors name exactly what is missing:
`error[E0599]: no variant or associated item named `ListPlugins` found for enum `Command``,
`cannot find struct `PluginHandler` in this scope`, `no variant named `Plugin` found for enum
`TopLevel``, `no method `to_command` found`, and in `router.rs` `this function takes 3 arguments
but 2 were supplied` for `RouterHandler::new`.

- [x] **Step 3: Implement**

**The commands.** In `crates/application/src/command.rs`, replace `CommandTarget` with:

```rust
/// Which handler executes a command.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommandTarget {
    /// Logging and diagnostics.
    Diagnostics,
    /// The audio engine.
    Engine,
    /// The plugin catalog.
    Plugins,
}
```

Add these variants at the end of `Command`, before its closing brace:

```rust
    /// List the known plugins with their status.
    ListPlugins,
    /// Look at the plugin folders again and report what they hold.
    RescanPlugins,
    /// Install an available plugin into the app-managed folder.
    InstallPlugin(PluginId),
    /// Remove an installed plugin; first-party plugins become available again.
    UninstallPlugin(PluginId),
    /// Enable or disable an installed plugin.
    SetPluginEnabled {
        /// Target plugin (CLAP id).
        id: PluginId,
        /// New state.
        enabled: bool,
    },
```

Extend the `kind()` match with these arms, and the `target()` match with this arm **before** the
final `_ => CommandTarget::Engine` arm:

```rust
            Self::ListPlugins => "ListPlugins",
            Self::RescanPlugins => "RescanPlugins",
            Self::InstallPlugin(_) => "InstallPlugin",
            Self::UninstallPlugin(_) => "UninstallPlugin",
            Self::SetPluginEnabled { .. } => "SetPluginEnabled",
```

```rust
            Self::ListPlugins
            | Self::RescanPlugins
            | Self::InstallPlugin(_)
            | Self::UninstallPlugin(_)
            | Self::SetPluginEnabled { .. } => CommandTarget::Plugins,
```

**The events.** In `crates/application/src/event.rs`, add `use crate::plugin_ports::PluginInfo;`
and `PluginId` to the `infamous_domain` import, then add these variants to `Event`:

```rust
    /// Answer to `ListPlugins`.
    PluginsListed(Vec<PluginInfo>),
    /// Answer to `RescanPlugins`: the freshly scanned list.
    PluginsRescanned(Vec<PluginInfo>),
    /// A plugin was installed into the app-managed folder.
    PluginInstalled(PluginId),
    /// A plugin was removed from the app-managed folder.
    PluginUninstalled(PluginId),
    /// A plugin was enabled or disabled.
    PluginEnabledChanged {
        /// The plugin.
        id: PluginId,
        /// New state.
        enabled: bool,
    },
```

**The handler.** Above the test module in `crates/application/src/plugin_handler.rs`, add:

```rust
use infamous_domain::PluginId;

use crate::command::{Command, CommandId};
use crate::error::AppError;
use crate::event::Event;
use crate::pipeline::CommandHandler;
use crate::plugin_ports::PluginCatalog;
use crate::ports::PortError;

/// Drives the plugin catalog: listing, scanning, installing, enabling and removing plugins.
pub struct PluginHandler<C> {
    catalog: C,
}

fn port(error: PortError) -> AppError {
    AppError::Port {
        port: "PluginCatalog",
        message: error.0,
    }
}

impl<C: PluginCatalog> PluginHandler<C> {
    /// A handler driving `catalog`.
    pub fn new(catalog: C) -> Self {
        Self { catalog }
    }
}

impl<C: PluginCatalog> CommandHandler for PluginHandler<C> {
    fn handle(&mut self, _id: CommandId, command: &Command) -> Result<Vec<Event>, AppError> {
        match command {
            Command::ListPlugins => Ok(vec![Event::PluginsListed(self.catalog.list())]),
            Command::RescanPlugins => {
                let plugins = self.catalog.rescan().map_err(port)?;
                Ok(vec![Event::PluginsRescanned(plugins)])
            }
            Command::InstallPlugin(id) => {
                self.catalog.install(id).map_err(port)?;
                Ok(vec![Event::PluginInstalled(id.clone())])
            }
            Command::UninstallPlugin(id) => {
                self.catalog.uninstall(id).map_err(port)?;
                Ok(vec![Event::PluginUninstalled(id.clone())])
            }
            Command::SetPluginEnabled { id, enabled } => {
                self.catalog.set_enabled(id, *enabled).map_err(port)?;
                Ok(vec![Event::PluginEnabledChanged {
                    id: id.clone(),
                    enabled: *enabled,
                }])
            }
            other => Err(AppError::Port {
                port: "PluginHandler",
                message: format!("not a plugin command: {}", other.kind()),
            }),
        }
    }
}
```

In `crates/application/src/lib.rs`, add `mod plugin_handler;` between `mod pipeline;` and
`mod plugin_ports;`, and `pub use plugin_handler::PluginHandler;` after `pub use
pipeline::{...};`.

**The router.** Replace `RouterHandler` in `crates/application/src/router.rs` with:

```rust
/// Routes by [`Command::target`].
pub struct RouterHandler<D, E, P> {
    diagnostics: D,
    engine: E,
    plugins: P,
}

impl<D: CommandHandler, E: CommandHandler, P: CommandHandler> RouterHandler<D, E, P> {
    /// A router over the diagnostics, engine and plugin handlers.
    pub fn new(diagnostics: D, engine: E, plugins: P) -> Self {
        Self {
            diagnostics,
            engine,
            plugins,
        }
    }
}

impl<D: CommandHandler, E: CommandHandler, P: CommandHandler> CommandHandler
    for RouterHandler<D, E, P>
{
    fn handle(&mut self, id: CommandId, command: &Command) -> Result<Vec<Event>, AppError> {
        match command.target() {
            CommandTarget::Diagnostics => self.diagnostics.handle(id, command),
            CommandTarget::Engine => self.engine.handle(id, command),
            CommandTarget::Plugins => self.plugins.handle(id, command),
        }
    }
}
```

The existing test `commands_go_to_the_handler_of_their_target` now needs a third argument: pass
`PluginHandler::new(FakePluginCatalog::default())` and add `FakePluginCatalog` to its imports.

**The CLI.** In `apps/cli/Cargo.toml`, add to `[dependencies]`:
`infamous-adapter-plugins.workspace = true` and `infamous-domain.workspace = true` (move
`infamous-domain` up from `[dev-dependencies]`; it is no longer test-only).

In `apps/cli/src/main.rs`:

1. Extend the imports: from `infamous_application` add `AppError, CommandHandler, CommandId,
   Event, PluginHandler, PluginStatus, RouterHandler`; add `use infamous_adapter_plugins::{
   CatalogConfig, FolderCatalog, PluginDirs, ProcessScanner};` and `use infamous_domain::PluginId;`.
2. Extend `TopLevel` and add `PluginCommand` plus its mapping:

```rust
#[derive(Subcommand)]
enum TopLevel {
    /// Inspect logs and log settings.
    #[command(subcommand)]
    Logs(LogsCommand),
    /// List and manage the CLAP plugin catalog.
    #[command(subcommand)]
    Plugin(PluginCommand),
}
```

```rust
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
    },
    /// Disable an installed plugin.
    Disable {
        /// CLAP id of the plugin.
        id: String,
    },
}

impl PluginCommand {
    /// The application command this subcommand asks for.
    fn to_command(self) -> Command {
        match self {
            Self::List => Command::ListPlugins,
            Self::Scan => Command::RescanPlugins,
            Self::Install { id } => Command::InstallPlugin(PluginId(id)),
            Self::Uninstall { id } => Command::UninstallPlugin(PluginId(id)),
            Self::Enable { id } => Command::SetPluginEnabled {
                id: PluginId(id),
                enabled: true,
            },
            Self::Disable { id } => Command::SetPluginEnabled {
                id: PluginId(id),
                enabled: false,
            },
        }
    }
}
```

3. Add two global options to `Cli` (after `otel_endpoint`):

```rust
    /// Folder holding the first-party `.clap` bundles and their manifest.
    #[arg(long, global = true)]
    bundled_plugins: Option<PathBuf>,
    /// Also list and load third-party plugins from the system folders (experimental).
    #[arg(long, global = true)]
    allow_third_party: bool,
```

4. Add the stand-in the router's engine arm needs, next to `SystemClock`:

```rust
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
```

5. In `run()`, replace the `Pipeline::new(DiagnosticsHandler::new(...))` block and the `match
   cli.command` with the following (the catalog opens after the logger is installed, so a failure
   still reaches the existing `main` error reporting — `error: {error:#}` on stderr, exit code 1):

```rust
    let exe_dir = std::env::current_exe()
        .context("cannot determine where this executable lives")?
        .parent()
        .map(Path::to_path_buf)
        .context("the executable path has no parent directory")?;
    let bundled = cli
        .bundled_plugins
        .clone()
        .unwrap_or_else(|| exe_dir.join("plugins"));
    let home = std::env::var("HOME")
        .ok()
        .filter(|value| !value.is_empty())
        .context("cannot determine the home directory (HOME is not set)")?;
    let dirs = PluginDirs::for_os(
        std::env::consts::OS,
        Path::new(&home),
        std::env::var_os("XDG_DATA_HOME").map(PathBuf::from).as_deref(),
        std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).as_deref(),
    );
    let catalog = FolderCatalog::open(
        CatalogConfig {
            bundled_dir: bundled,
            dirs,
            allow_third_party: cli.allow_third_party,
        },
        Box::new(ProcessScanner::new(exe_dir.join("infamous-plugin-scan"))),
    )?;
    let pipeline = Pipeline::new(RouterHandler::new(
        DiagnosticsHandler::new(runtime.clone(), FileLogStore),
        NoEngine,
        PluginHandler::new(catalog),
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
    };
```

6. Add the two functions the match arm and the output need:

```rust
fn plugins(app: &mut Application, command: PluginCommand) -> anyhow::Result<()> {
    for event in app.execute(command.to_command())? {
        match event {
            Event::PluginsListed(list) | Event::PluginsRescanned(list) => {
                for plugin in list {
                    println!(
                        "{}  {}  {} {}",
                        plugin.id.0,
                        status_text(&plugin.status),
                        plugin.name,
                        plugin.version
                    );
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
```

The catalog is dropped when `run()` returns; `FolderCatalog`'s `Drop` records the clean exit, so
`plugin` subcommands never leave a plugin marked active.

- [x] **Step 4: Run to verify they pass**

Run: `cargo test -p infamous-application && cargo test -p infamous-cli`
Expected: PASS — the four `plugin_handler` tests, the extended router test
`commands_go_to_the_handler_of_their_target`,
`plugin_commands_have_stable_names_and_the_plugin_target`,
`the_plugin_subcommands_build_the_right_commands`, and the pre-existing tests.

- [x] **Step 5: Lint and commit**

Run: `cargo clippy --workspace --all-targets --all-features -- -D warnings && cargo fmt --all
--check && cargo xtask arch-check`
Expected: clean. `cargo xtask arch-check` must accept `apps/*` depending on every layer, which is
what lets the CLI use `infamous-adapter-plugins`.

```bash
git add crates/application apps/cli
git commit -m "feat(application): add plugin catalog commands and CLI subcommands"
```

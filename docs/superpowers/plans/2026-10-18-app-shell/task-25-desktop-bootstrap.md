# Task 25 — `apps/desktop`: the composition root and a headless walking skeleton

> Task 25 of the app shell plan. Read [`shared-constraints.md`](shared-constraints.md) first.
>
> **Depends on:** Task 10, Task 12, Task 13, Task 14, Task 15, Task 16, Task 18, Task 19, Task 20, Task 21, Task 22 · **Can run in parallel with:** none · **Shared files (append conflicts possible):** root Cargo.toml

The desktop crate and its composition root, **without any window yet**. By the end of this task a
headless test drives the whole stack through `Application::execute` with the fake audio backend: create
a project, import a generated WAV, play it, see peaks on the telemetry handle, save, export, close,
reopen and see the stem come back. Everything later (model, pump, views) sits on this.

Layout (`apps/desktop`): a library crate `infamous_desktop` (all logic, testable headless) and the
binary `infamous-audio-desktop` (`src/main.rs`, a few lines). Cargo feature `gui` (default) will pull
in `vizia`, `rfd` and the `ui-kit` views (Task 28); without it the crate builds and tests in seconds and
without the Skia download.

**Threading (spec S5).** `bootstrap::build` must be called on the process main thread and the returned
`Runtime` must stay on it: it owns the `NativeEngine` (CLAP plugin instances are created here).
`Runtime` is deliberately `!Send` (it holds an `Rc`); a compile-fail doc test pins that.

**Files:**
- Create: `apps/desktop/Cargo.toml`, `src/{main.rs,lib.rs,paths.rs,bootstrap.rs,export.rs,catalog.rs}`,
  `tests/headless.rs`
- Modify: root `Cargo.toml` (member `apps/desktop`)

**Interfaces:**
- Consumes: everything from Tasks 5–24 (`SessionHandler` builders, `SettingsHandler`, `FolderRepository`,
  `FileSettings`, `ThreadJobRunner`, `FileStemImporter`, `FolderLegacyScanner`, `EngineTelemetryHandle`,
  `NativeEngine`, `ClapEffectResolver`, `FolderCatalog`, `ProcessScanner`, logging adapter).
- Produces (`infamous_desktop`):
  - `Paths { pub settings_file, pub log_dir, pub status_file, pub plugin_state_file, pub managed_plugins: Option<PathBuf>, pub bundled_plugins: PathBuf }`;
    `Paths::for_os(os: &str, home: &Path, xdg: &XdgDirs, exe_dir: &Path) -> Paths`;
    `Paths::under(root: &Path) -> Paths` (everything below `root`, for tests and `--data-dir`);
    `XdgDirs { pub config: Option<PathBuf>, pub state: Option<PathBuf> }` (the decoded audio lives in each project's `cache/`, so there is no user cache folder).
  - `Options { pub paths: Paths, pub fake_audio: bool, pub allow_third_party_override: Option<bool> }`.
  - `Runtime { pub app: Application, pub telemetry: EngineTelemetryHandle, pub settings: AppSettings, pub startup_notices: Vec<String>, pub paths: Paths, pub plugin_state_file: PathBuf, pub fake_backend: Option<FakeBackend>, .. }`
    with `Runtime::execute(&mut self, Command) -> Result<Vec<Event>, AppError>` (= `app.execute`),
    `Runtime::drain_jobs(&mut self) -> Vec<Event>` (polls the job runner and feeds each `JobEvent` back as
    `Command::JobUpdate`, collecting the events) and `Runtime::shutdown(self)`.
  - `bootstrap::build(options: Options) -> anyhow::Result<Runtime>`.
  - `OfflineMixExporter::new(locator: Arc<dyn PluginLocator>) -> Self` implementing `MixExporter` (reads `ExportJob::cache_dir`).
  - `SharedCatalog(Arc<FolderCatalog>)`: `PluginCatalog + PluginLocator` by delegation (the engine needs
    the locator half, the plugin handler the catalog half, both over the same catalog).

- [x] **Step 1: Crate skeleton**

`apps/desktop/Cargo.toml`:

```toml
[package]
name = "infamous-desktop"
description = "The infamous-audio desktop app (composition root)."
version.workspace = true
edition.workspace = true
rust-version.workspace = true
license.workspace = true
publish.workspace = true

[lib]
name = "infamous_desktop"
path = "src/lib.rs"

[[bin]]
name = "infamous-audio-desktop"
path = "src/main.rs"

[features]
default = ["gui"]
# The window, widgets and file dialogs. Off for headless tests and quick builds.
gui = []

[dependencies]
anyhow.workspace = true
clap.workspace = true
infamous-adapter-audio-files.workspace = true
infamous-adapter-engine.workspace = true
infamous-adapter-jobs.workspace = true
infamous-adapter-legacy-import.workspace = true
infamous-adapter-logging.workspace = true
infamous-adapter-plugins.workspace = true
infamous-adapter-settings.workspace = true
infamous-adapter-storage.workspace = true
infamous-application.workspace = true
infamous-domain.workspace = true
infamous-units.workspace = true
tracing.workspace = true
uuid.workspace = true

[dev-dependencies]
hound.workspace = true
tempfile.workspace = true
infamous-application = { workspace = true, features = ["fakes"] }

[lints]
workspace = true
```

(The `gui` feature is empty for now; Task 28 makes it enable `dep:vizia`, `dep:rfd` and the
`infamous-ui-kit` GUI feature.) `src/lib.rs`: crate docs, `pub mod bootstrap; pub mod catalog; pub mod
export; pub mod paths;` and re-exports. `src/main.rs`:

```rust
//! `infamous-audio-desktop`.

use std::process::ExitCode;

fn main() -> ExitCode {
    match infamous_desktop::run(std::env::args_os()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("error: {error:#}");
            ExitCode::FAILURE
        }
    }
}
```

with a stub `pub fn run(args: impl Iterator<Item = std::ffi::OsString>) -> anyhow::Result<()>` in
`lib.rs` that does nothing yet (Task 28 fills it). `main.rs` needs `#![allow(clippy::print_stderr)]`
only if the workspace lint table denies it (it denies `print_stdout`, not stderr).

Run `cargo build -p infamous-desktop --no-default-features` and `cargo xtask arch-check` — Expected: green.

- [x] **Step 2: Write the failing tests for `paths`**

`src/paths.rs`, tests only:

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn none() -> XdgDirs {
        XdgDirs {
            config: None,
            state: None,
        }
    }

    #[test]
    fn linux_defaults_follow_the_xdg_layout() {
        let p = Paths::for_os(
            "linux",
            Path::new("/home/me"),
            &none(),
            Path::new("/opt/ia"),
        );
        assert_eq!(
            p.settings_file,
            Path::new("/home/me/.config/infamous-audio/settings.toml")
        );
        assert_eq!(
            p.log_dir,
            Path::new("/home/me/.local/state/infamous-audio/logs")
        );
        assert_eq!(
            p.status_file,
            Path::new("/home/me/.local/state/infamous-audio/status.json")
        );
        assert_eq!(p.bundled_plugins, Path::new("/opt/ia/plugins"));
    }

    #[test]
    fn absolute_xdg_overrides_are_used_and_relative_ones_ignored() {
        let xdg = XdgDirs {
            config: Some("/cfg".into()),
            state: Some("relative".into()),
        };
        let p = Paths::for_os("linux", Path::new("/home/me"), &xdg, Path::new("/x"));
        assert_eq!(
            p.settings_file,
            Path::new("/cfg/infamous-audio/settings.toml")
        );
        assert_eq!(
            p.log_dir,
            Path::new("/home/me/.local/state/infamous-audio/logs")
        );
    }

    #[test]
    fn macos_uses_library_folders() {
        let p = Paths::for_os(
            "macos",
            Path::new("/Users/me"),
            &none(),
            Path::new("/Applications/ia.app/Contents/MacOS"),
        );
        assert_eq!(
            p.settings_file,
            Path::new("/Users/me/Library/Application Support/infamous-audio/settings.toml")
        );
        assert_eq!(
            p.log_dir,
            Path::new("/Users/me/Library/Logs/infamous-audio")
        );
        assert_eq!(
            p.status_file,
            Path::new("/Users/me/Library/Application Support/infamous-audio/status.json")
        );
    }

    #[test]
    fn under_puts_everything_below_one_folder() {
        let p = Paths::under(Path::new("/tmp/t"));
        for path in [&p.settings_file, &p.log_dir, &p.status_file] {
            assert!(path.starts_with("/tmp/t"), "{path:?}");
        }
    }

    /// The plugin catalogue's crash ledger is the platform's own ledger: the desktop app
    /// and the CLI open the catalogue on the same file, so both see the same crash
    /// suspects. The ledger is guarded by a lease per process, which is what lets a CLI
    /// command run beside a running app without turning its plugins into crash suspects.
    #[test]
    fn the_app_and_the_cli_share_one_plugin_ledger() {
        let home = Path::new("/home/me");
        for xdg in [
            none(),
            XdgDirs {
                config: Some("/cfg".into()),
                state: None,
            },
        ] {
            let paths = Paths::for_os("linux", home, &xdg, Path::new("/opt/ia"));
            // The data home does not take part in the ledger's path.
            let dirs = PluginDirs::for_os("linux", home, None, xdg.config.as_deref())
                .expect("linux has plugin folders");
            assert_eq!(paths.plugin_state_file, dirs.state_file);
        }
        let home = Path::new("/Users/me");
        let paths = Paths::for_os("macos", home, &none(), Path::new("/opt/ia"));
        let dirs = PluginDirs::for_os("macos", home, None, None).expect("macos has plugin folders");
        assert_eq!(paths.plugin_state_file, dirs.state_file);
    }

    /// A test that builds a runtime must not write into the user's home: the ledger of a
    /// test run lies in the test's own folder, not in the platform's.
    #[test]
    fn a_test_run_keeps_the_plugin_ledger_out_of_the_user_s_home() {
        let p = Paths::under(Path::new("/tmp/t"));
        assert!(
            p.plugin_state_file.starts_with("/tmp/t"),
            "{:?}",
            p.plugin_state_file
        );
    }
}
```

- [x] **Step 3: Run to verify they fail** — `cargo test -p infamous-desktop --no-default-features paths`
  (FAIL: compile — `cannot find type Paths in this scope`).

- [x] **Step 4: Implement `paths.rs`**

```rust
//! Where the app keeps its files on each platform (spec section 7, overview section 3).

use std::path::{Path, PathBuf};

/// Overrides from the XDG environment variables; only absolute values count.
#[derive(Debug, Clone, Default)]
pub struct XdgDirs {
    /// `XDG_CONFIG_HOME`.
    pub config: Option<PathBuf>,
    /// `XDG_STATE_HOME`.
    pub state: Option<PathBuf>,
}

/// Every location the composition root needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Paths {
    /// `settings.toml`.
    pub settings_file: PathBuf,
    /// Log files.
    pub log_dir: PathBuf,
    /// The status snapshot for the diagnostics MCP server.
    pub status_file: PathBuf,
    /// The plugin catalogue's crash ledger (the enabled plugins and the crash list).
    ///
    /// It is the platform's own ledger, the one the CLI uses as well: the two binaries
    /// must see the same crash suspects, and the ledger is guarded by a lease per process.
    /// A test that builds a runtime with [`Paths::under`] puts it in the test's own folder,
    /// so the test never writes into the user's home.
    pub plugin_state_file: PathBuf,
    /// Where the plugins the user installed live.
    ///
    /// `None` means the platform's own folder: the CLI installs there too, and the app
    /// must see the plugins the CLI installed. [`Paths::under`] puts them in the app's own
    /// folder instead, so a test — and `--data-dir` — never writes into the user's home.
    pub managed_plugins: Option<PathBuf>,
    /// The first-party `.clap` bundles and their manifest.
    pub bundled_plugins: PathBuf,
}

fn absolute(dir: &Option<PathBuf>) -> Option<&Path> {
    dir.as_deref().filter(|p| p.is_absolute())
}

impl Paths {
    /// The platform's locations.
    ///
    /// `os` is the value of [`std::env::consts::OS`]; the XDG overrides count only when they
    /// are absolute, as the XDG Base Directory specification says. macOS keeps its files in
    /// its own library folders and ignores the XDG variables.
    pub fn for_os(os: &str, home: &Path, xdg: &XdgDirs, exe_dir: &Path) -> Self {
        let bundled_plugins = exe_dir.join("plugins");
        if os == "macos" {
            let support = home.join("Library/Application Support/infamous-audio");
            return Self {
                settings_file: support.join("settings.toml"),
                log_dir: home.join("Library/Logs/infamous-audio"),
                status_file: support.join("status.json"),
                plugin_state_file: support.join("plugins-state.json"),
                bundled_plugins,
            };
        }
        let config = absolute(&xdg.config).map_or_else(|| home.join(".config"), Path::to_path_buf);
        let state =
            absolute(&xdg.state).map_or_else(|| home.join(".local/state"), Path::to_path_buf);
        Self {
            settings_file: config.join("infamous-audio/settings.toml"),
            log_dir: state.join("infamous-audio/logs"),
            status_file: state.join("infamous-audio/status.json"),
            // The platform's own ledger, where the CLI keeps it too: the crash list is
            // shared state between two binaries.
            plugin_state_file: config.join("infamous-audio/plugins-state.json"),
            bundled_plugins,
        }
    }

    /// Everything below `root`; the plugin folder is `root/plugins` (tests install fixtures there).
    pub fn under(root: &Path) -> Self {
        Self {
            settings_file: root.join("config/settings.toml"),
            log_dir: root.join("logs"),
            status_file: root.join("state/status.json"),
            plugin_state_file: root.join("state/plugins-state.json"),
            bundled_plugins: root.join("plugins"),
        }
    }
}
```

Run: `cargo test -p infamous-desktop --no-default-features paths` — Expected: 6 passed. (The settings
adapter's `default_settings_path` from Task 19 is for callers that need only that file; `Paths`
duplicates the rule for the whole set so there is a single place that lists locations. The plugin
ledger's rule is duplicated the same way — it is pinned by
`the_app_and_the_cli_share_one_plugin_ledger`, which compares `Paths` with the catalogue's own
`PluginDirs::for_os`.)

- [x] **Step 5: `catalog.rs` and `export.rs`**

`catalog.rs`:

```rust
//! One plugin catalog shared by the plugin handler and the engine's plugin resolver.
//!
//! The catalog answers two questions: "what plugins are there?" (the plugin handler) and
//! "where is the file of this plugin?" (the engine, which loads it). Both must see the same
//! folder, so one [`FolderCatalog`] is shared and wrapped in an [`Arc`].

use std::sync::Arc;

use infamous_adapter_plugins::FolderCatalog;
use infamous_application::{
    LocateError, PluginCatalog, PluginInfo, PluginLocation, PluginLocator, PortError,
};
use infamous_domain::PluginId;

/// `Arc<FolderCatalog>` that is both halves of the catalog port.
#[derive(Clone)]
pub struct SharedCatalog(pub Arc<FolderCatalog>);

impl PluginLocator for SharedCatalog {
    fn locate(&self, id: &PluginId) -> Result<PluginLocation, LocateError> {
        self.0.locate(id)
    }
}

impl PluginCatalog for SharedCatalog {
    fn list(&self) -> Vec<PluginInfo> {
        self.0.list()
    }

    fn rescan(&self) -> Result<Vec<PluginInfo>, PortError> {
        self.0.rescan()
    }

    fn install(&self, id: &PluginId) -> Result<(), PortError> {
        self.0.install(id)
    }

    fn uninstall(&self, id: &PluginId) -> Result<(), PortError> {
        self.0.uninstall(id)
    }

    fn set_enabled(&self, id: &PluginId, enabled: bool) -> Result<(), PortError> {
        self.0.set_enabled(id, enabled)
    }
}
```

`export.rs`:

```rust
//! The offline exporter: its own engine, built on the job's thread.
//!
//! An export runs on a worker thread and must not touch the live engine: CLAP wants every
//! plugin instance to live and die on the thread that created it. The exporter therefore
//! builds its own [`OfflineEngine`] inside the job, with its own resolver and its own
//! source cache over the job's `cache/` folder.

use std::sync::Arc;

use infamous_adapter_audio_files::{FileSourceCache, WavFileFactory};
use infamous_adapter_engine::{ClapEffectResolver, EffectRegistry, OfflineEngine};
use infamous_application::{
    CancelToken, ExportJob, MixExporter, PluginLocator, RenderError, RenderMix, RenderMixRequest,
    RenderOutcome, RenderPhase, SourceOpener,
};

/// Renders an [`ExportJob`] to a WAV file without touching the live engine.
pub struct OfflineMixExporter {
    locator: Arc<dyn PluginLocator>,
}

impl OfflineMixExporter {
    /// An exporter finding plugins through `locator`; prepared audio comes from each job's `cache_dir`.
    pub fn new(locator: Arc<dyn PluginLocator>) -> Self {
        Self { locator }
    }
}

impl MixExporter for OfflineMixExporter {
    fn export(
        &self,
        job: &ExportJob,
        cancel: &CancelToken,
        progress: &mut dyn FnMut(f32),
    ) -> Result<RenderOutcome, RenderError> {
        let mut registry = EffectRegistry::with_builtin();
        registry.register_resolver(
            "clap:",
            Arc::new(ClapEffectResolver::new(Arc::clone(&self.locator))),
        );
        let opener: Arc<dyn SourceOpener> = Arc::new(FileSourceCache::new(&job.cache_dir));
        let engine = OfflineEngine::new(registry, opener);
        let request = RenderMixRequest {
            spec: &job.spec,
            start: job.start,
            end: job.end,
            path: &job.path,
            format: job.format,
            mode: job.mode,
            target_lufs: job.target_lufs,
            ceiling_db: job.ceiling_db,
            block_frames: job.block_frames,
        };
        let total = (job.end.0.saturating_sub(job.start.0)).max(1) as f32;
        RenderMix::new(&engine, &WavFileFactory).run(&request, cancel, &mut |phase, done| {
            let base = if phase == RenderPhase::Measure {
                0.0
            } else {
                0.5
            };
            progress(base + 0.5 * (done.0 as f32 / total).min(1.0));
        })
    }
}
```

(`FileSourceCache` implements `SourceOpener` — Task 0 confirms. `RenderPhase` must derive `PartialEq`;
it derives `Copy, PartialEq, Eq` today.)

- [x] **Step 6: Write the failing walking-skeleton test**

`tests/headless.rs`:

```rust
//! The whole stack, headless: fake audio device, real files, real jobs.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use infamous_adapter_plugins::PluginDirs;
use infamous_application::{Command, EngineTelemetry, Event, ExportRequest};
use infamous_desktop::bootstrap::{Options, Runtime, build};
use infamous_desktop::paths::Paths;
use infamous_domain::{ExportFormat, ExportMode, ProjectName};
use infamous_units::SampleRate;

fn tone(path: &Path, rate: u32, frames: u32) {
    let spec = hound::WavSpec {
        channels: 2,
        sample_rate: rate,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut w = hound::WavWriter::create(path, spec).unwrap();
    for n in 0..frames {
        let v = ((2.0 * std::f32::consts::PI * 440.0 * n as f32 / rate as f32).sin()
            * 0.5
            * 32_767.0) as i16;
        w.write_sample(v).unwrap();
        w.write_sample(v).unwrap();
    }
    w.finalize().unwrap();
}

fn runtime(root: &Path) -> Runtime {
    build(Options {
        paths: Paths::under(root),
        fake_audio: true,
        allow_third_party_override: None,
    })
    .unwrap()
}

/// Drains job results until `done` accepts the events seen so far (ten seconds at most).
fn until(rt: &mut Runtime, done: impl Fn(&[Event]) -> bool) -> Vec<Event> {
    let mut all = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline {
        all.extend(rt.drain_jobs());
        if done(&all) {
            return all;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("timed out; saw {all:?}");
}

#[test]
fn a_project_is_created_imported_played_saved_exported_and_reopened() {
    let root = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(root.path().join("in")).unwrap();
    let wav = root.path().join("in/kick.wav");
    tone(&wav, 44_100, 44_100);
    let mut rt = runtime(root.path());
    let parent = root.path().join("projects");
    std::fs::create_dir_all(&parent).unwrap();

    // create and import
    let events = rt
        .execute(Command::NewProject {
            name: ProjectName::new("Song").unwrap(),
            parent: parent.clone(),
            sample_rate: SampleRate(48_000),
        })
        .unwrap();
    assert!(matches!(events[0], Event::ProjectOpened { .. }));
    rt.execute(Command::ImportStems(vec![wav])).unwrap();
    let events = until(&mut rt, |e| {
        e.iter().any(|x| matches!(x, Event::StemAdded { .. }))
    });
    assert!(events.iter().any(|e| matches!(e, Event::JobFinished(_))));

    // play: the fake device is driven by hand
    rt.execute(Command::Play).unwrap();
    let backend = rt.fake_backend.clone().unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut heard = false;
    while Instant::now() < deadline && !heard {
        heard = backend.drive(256).iter().any(|v| *v != 0.0);
    }
    assert!(heard, "the imported stem is audible");
    // a few more blocks, so the fade-in has finished and the meters show the steady level
    for _ in 0..16 {
        backend.drive(256);
    }
    let snapshot = rt.telemetry.snapshot();
    assert!(snapshot.master.left > 0.1, "{:?}", snapshot.master);
    assert_eq!(snapshot.stems.len(), 1);
    rt.execute(Command::Pause).unwrap();

    // save, export
    rt.execute(Command::SaveProject).unwrap();
    let mix = root.path().join("mix.wav");
    rt.execute(Command::ExportMix(Box::new(ExportRequest {
        path: mix.clone(),
        format: ExportFormat::Float32,
        mode: ExportMode::Peak,
        target_lufs: -23.0,
        ceiling_db: -1.0,
    })))
    .unwrap();
    until(&mut rt, |e| {
        e.iter().any(|x| matches!(x, Event::ExportFinished { .. }))
    });
    let reader = hound::WavReader::open(&mix).unwrap();
    assert_eq!(reader.spec().channels, 2);
    assert!(
        (i64::from(reader.duration()) - 48_000).abs() < 100,
        "{} frames",
        reader.duration()
    );

    // close and reopen: the stem comes back through a prepare job
    rt.execute(Command::CloseProject {
        discard_changes: false,
    })
    .unwrap();
    let project_dir: PathBuf = parent.join("Song.infamous");
    rt.execute(Command::OpenProject {
        path: project_dir,
        read_only: false,
    })
    .unwrap();
    until(&mut rt, |e| {
        e.iter().any(|x| matches!(x, Event::StemReady { .. }))
    });
    rt.shutdown();
}

#[test]
fn build_with_a_corrupt_settings_file_starts_with_defaults_and_a_notice() {
    let root = tempfile::tempdir().unwrap();
    let paths = Paths::under(root.path());
    std::fs::create_dir_all(paths.settings_file.parent().unwrap()).unwrap();
    std::fs::write(&paths.settings_file, "this is [not toml").unwrap();
    let rt = build(Options {
        paths,
        fake_audio: true,
        allow_third_party_override: None,
    })
    .unwrap();
    assert_eq!(rt.settings, infamous_domain::AppSettings::default());
    assert!(
        rt.startup_notices
            .iter()
            .any(|n| n.contains("settings.toml")),
        "{:?}",
        rt.startup_notices
    );
    rt.shutdown();
}

/// The plugin catalogue's crash ledger is a shared, leased file: the app and the CLI open
/// the catalogue on the platform's own ledger, but a test run must not write into the
/// user's home — it uses `Paths::under`, so its ledger lies in the test's own folder.
#[test]
fn a_test_run_keeps_the_plugin_ledger_out_of_the_user_s_home() {
    let root = tempfile::tempdir().unwrap();
    let paths = Paths::under(root.path());

    // Where the platform puts the ledger, and whether that folder is there already.
    let home = std::env::var_os("HOME").map(PathBuf::from).expect("HOME is set");
    let platform = PluginDirs::for_os(
        std::env::consts::OS,
        &home,
        std::env::var_os("XDG_DATA_HOME").map(PathBuf::from).as_deref(),
        std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .as_deref(),
    )
    .expect("the platform has plugin folders");
    let user_dir = platform
        .state_file
        .parent()
        .expect("the ledger lives in a folder")
        .to_path_buf();
    let user_dir_existed = user_dir.exists();

    let rt = build(Options {
        paths,
        fake_audio: true,
        allow_third_party_override: None,
    })
    .unwrap();

    // The catalogue wrote its ledger in the test's own folder ...
    assert_eq!(rt.plugin_state_file, rt.paths.plugin_state_file);
    assert!(
        rt.plugin_state_file.starts_with(root.path()),
        "{:?}",
        rt.plugin_state_file
    );
    // ... and not at the platform's place in the user's home.
    assert_ne!(rt.plugin_state_file, platform.state_file);
    // The ledger really was written there.
    assert!(
        rt.plugin_state_file.is_file(),
        "the catalogue wrote its ledger to {:?}",
        rt.plugin_state_file
    );
    // The user's own folder was not created by this build.
    assert_eq!(
        user_dir.exists(),
        user_dir_existed,
        "the build wrote into {}",
        user_dir.display()
    );
    rt.shutdown();
}
```

- [x] **Step 7: Run to verify it fails** — `cargo test -p infamous-desktop --no-default-features --test headless`
  (FAIL: `unresolved imports infamous_desktop::bootstrap::{Options, Runtime, build}`).

- [x] **Step 8: Implement `bootstrap.rs`**

Follow `apps/cli/src/main.rs` for the logging and catalog wiring (`LoggingConfig`, `build`,
`set_global_default`, `FolderCatalog::open`, `ProcessScanner::new(exe_dir.join("infamous-plugin-scan"))`,
`PluginDirs::for_os`). Structure:

```rust
pub struct Options {
    pub paths: Paths,
    pub fake_audio: bool,
    pub allow_third_party_override: Option<bool>,
}

pub struct Runtime {
    pub app: Application,
    pub telemetry: EngineTelemetryHandle,
    pub settings: AppSettings,
    pub startup_notices: Vec<String>,
    pub paths: Paths,
    pub plugin_state_file: PathBuf,
    pub fake_backend: Option<FakeBackend>,
    jobs: Rc<dyn JobRunner>,
    catalog: SharedCatalog,
    logging: LoggingRuntime,
    _subscriber: Option<tracing::dispatcher::DefaultGuard>,
}
```

`build` reads the settings first, then builds the logging, then opens the catalog, then builds the
engine around a backend, and finally assembles the pipeline:

```rust
pub fn build(options: Options) -> anyhow::Result<Runtime> {
    let Options {
        paths,
        fake_audio,
        allow_third_party_override,
    } = options;
    let mut notices = Vec::new();

    // The settings come first: they decide the engine's buffer and the third-party switch.
    let file = FileSettings::new(paths.settings_file.clone());
    let loaded = file.load();
    if let Some(notice) = loaded.notice {
        notices.push(notice);
    }
    notices.extend(
        loaded
            .warnings
            .iter()
            .map(|warning| format!("{}: {}", warning.field, warning.message)),
    );
    let mut settings = loaded.settings;
    if let Some(flag) = allow_third_party_override {
        settings.plugins.allow_third_party = flag;
    }
    // ... logging, catalog, engine (see the full source below)
}
```

**The plugin catalogue's crash ledger.** `PluginDirs::for_os` puts the ledger in the user's config
folder (`~/.config/infamous-audio/plugins-state.json` on Linux) — and that is where it belongs: the
ledger is **shared state between two binaries**. The desktop app and the CLI must open the
catalogue on the same file, so both see the same crash suspects; the CLI's "this plugin crashed,
confirm before enabling" flow needs the desktop app's suspects, and the desktop app needs the
CLI's. The ledger is guarded by a **lease per process** (sub-project 2's I2), which is what lets a
CLI command run beside a running app without turning its plugins into crash suspects.

`Paths::for_os` therefore names the platform's own ledger, and the composition root hands that
path to the catalogue. The managed and the third-party folders (which hold code, not state) stay
where the platform says:

```rust
    let mut dirs = PluginDirs::for_os(
        std::env::consts::OS,
        &home,
        std::env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .as_deref(),
        std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .as_deref(),
    )?;
    // The crash ledger is shared state: the app and the CLI must open the catalogue on the
    // same file, so both see the same crash suspects (the ledger is guarded by a lease per
    // process). `Paths` names the platform's own ledger, so this is the platform's path for
    // the app — and the test's own folder for a test run, which keeps the test out of the
    // user's home. The managed and the third-party folders stay where the platform says:
    // they hold code, not state.
    dirs.state_file = paths.plugin_state_file.clone();
```

The one place that decides is `Paths`: `Paths::for_os` gives the platform's ledger (the path the
CLI uses as well — pinned by `the_app_and_the_cli_share_one_plugin_ledger`), and `Paths::under`
gives the test's own folder, which is what keeps a headless test out of the user's home.

**The process-wide logging.** The first runtime of the process installs its subscriber
process-wide, so the engine, the jobs and the adapters log into the same files. A runtime that
finds the global subscriber already taken keeps its own subscriber for its own thread, and the
log files are closed when the last runtime of the process goes away — the logging adapter's
`close` sends the output to stderr afterwards, so a runtime that closed the files while another
one was still running would send that one's log lines to stderr.

```rust
fn install(dispatch: tracing::Dispatch) -> Option<tracing::dispatcher::DefaultGuard> {
    // The decision and the installation are one step, so two runtimes that start at the
    // same time cannot both believe they own the process-wide subscriber.
    let _guard = SUBSCRIBER.lock().unwrap_or_else(PoisonError::into_inner);
    if tracing::dispatcher::has_been_set() {
        Some(tracing::dispatcher::set_default(&dispatch))
    } else {
        let _ = tracing::dispatcher::set_global_default(dispatch);
        None
    }
}
```

where `parts` is a small private struct bundling the shared handles (`jobs`, `importer`, `exporter`, the
`SwitchableSourceStore` `store`, `catalog`, `file` settings repository, `logging`, `settings`), and a private generic
`fn assemble<B: AudioBackend + 'static>(backend: B, config: EngineConfig, registry: EffectRegistry, opener: Arc<dyn SourceOpener>, parts: &Parts) -> (Application, EngineTelemetryHandle)` that
creates `NativeEngine::new(config, Arc::new(registry), opener, backend)`, takes
`let telemetry = engine.telemetry();`, builds

```rust
let session = SessionHandler::new(engine)
    .with_repository(Box::new(FolderRepository::new(env!("CARGO_PKG_VERSION"))))
    .with_cache_location(Arc::new(parts.store.clone()))
    .with_jobs(Rc::clone(&parts.jobs), Arc::clone(&parts.importer))
    .with_exporter(Arc::clone(&parts.exporter))
    .with_legacy(Box::new(FolderLegacyScanner::new()));
let pipeline = Pipeline::new(RouterHandler::new(
    DiagnosticsHandler::new(parts.logging.clone(), FileLogStore),
    session,
    PluginHandler::new(parts.catalog.clone()),
    SettingsHandler::new(parts.file.clone(), parts.settings.clone()),
))
.with(TracingMiddleware::new(SystemClock))
.with(MetricsMiddleware::new(
    OtelMetrics::new(parts.logging.meter()),
    SystemClock,
));
```

**On an unsupported platform** — `PluginDirs::for_os` returns `Err(UnsupportedPlatform(os))` for every
system but `"linux"` and `"macos"` (`crates/adapters/plugins/src/layout.rs:31`). `build` propagates that
error with `?` (`anyhow` turns it into the message *"plugin folders are not defined for the operating
system \"windows\" (supported: linux, macos)"*), the app **refuses to start** and the composition root
never gets a half-built runtime. The CLI does the same (`apps/cli/src/main.rs:296`), so the two agree
on what happens on such a system.

(`SystemClock` is the one defined in `apps/cli/src/main.rs`; copy the 6-line struct into
`bootstrap.rs`.) `build` calls `assemble(FakeBackend::new(vec![48_000], 48_000), ..)` when `fake_audio`
(keeping a clone in `fake_backend`) and `assemble(CpalBackend::default(), ..)` otherwise (use the
constructor Task 0 recorded). `Runtime::drain_jobs`:

```rust
    pub fn drain_jobs(&mut self) -> Vec<Event> {
        let mut events = Vec::new();
        for job in self.jobs.poll() {
            match self.app.execute(Command::JobUpdate(job)) {
                Ok(mut produced) => events.append(&mut produced),
                Err(error) => tracing::warn!(%error, "a job result could not be applied"),
            }
        }
        events
    }
```

`Runtime::shutdown(self)` calls `catalog.0.shutdown()` and `logging.shutdown()`. The compile-fail
doc test on `Runtime`:

```rust
/// ```compile_fail
/// fn needs_send<T: Send>() {}
/// needs_send::<infamous_desktop::bootstrap::Runtime>();
/// ```
```

- [x] **Step 9: Run to verify it passes**

Run: `cargo test -p infamous-desktop --no-default-features` — Expected: all pass (paths 6, headless 3,
doc test 1). The headless test was run three times to catch timing flakiness: green every time.

- [x] **Step 10: Gate and commit**

```bash
mise run rs-check
git add -A Cargo.toml Cargo.lock apps/desktop
git commit -m "feat(desktop): composition root and a headless walking skeleton"
```

## Follow-up 1 — the plugin catalogue must not write into the user's home

Two defects the first implementation of this task left behind were fixed in
`fix/app-shell-task-25-home`:

1. **The headless test wrote the plugin catalogue's crash ledger into the user's own
   `~/.config/infamous-audio/`.** The ledger is shared and leased (it records which plugins
   crashed, and a second process refuses to work beside a live lease), so a test that wrote it
   could corrupt the user's ledger, take a lease that a running app would refuse, and make the
   test depend on the user's home directory. `Paths` gained a `plugin_state_file` field and
   `build` hands that path to the catalogue, so a test run (`Paths::under`) writes its ledger
   into the test's own folder. The headless test
   (`a_test_run_keeps_the_plugin_ledger_out_of_the_user_s_home`) proves it: the resolved ledger
   path lies under the test's folder, it is not the platform's path in the user's home, the ledger
   really was written there, and the user's own folder was neither created nor written.
   *Follow-up 1 also moved the app's own ledger into the app's state directory; that was wrong
   and follow-up 2 below puts it back to the platform's own ledger.*
2. **The headless test's output was full of log lines.** `Runtime::shutdown` closed the log files,
   which switches the log writer to stderr (the logging adapter's `close` has no other mode), so
   with several runtimes in one process the later ones logged to stderr — about 110 JSON lines per
   run. The logging adapter was not changed. The composition root now owns the logging properly:
   the first runtime of the process installs its subscriber process-wide, a runtime that finds the
   global subscriber already taken keeps its own subscriber for its own thread, and the files are
   closed when the last runtime goes away. The headless test's stderr is now empty.

## Follow-up 2 — the app and the CLI share one plugin crash ledger

Follow-up 1 moved the ledger to the app's *state* directory, which was wrong: the ledger is
**shared state between two binaries**, and the plan of this sub-project says that "the desktop app
and the CLI must open the catalog through the same `FolderCatalog` API" so that both see the same
suspects. Two ledgers mean neither does — the CLI's "this plugin crashed, confirm before enabling"
flow would not see the desktop app's suspects and the desktop app would not see the CLI's.

The bug was a **test** bug, not an app bug: only the test had to stay out of the user's home. So
follow-up 2 (`fix/app-shell-task-25-ledger`) puts the ledger back:

- `Paths::for_os` names the **platform's own** ledger — the same path `PluginDirs::for_os` gives
  for `state_file` (`~/.config/infamous-audio/plugins-state.json` on Linux,
  `~/Library/Application Support/infamous-audio/plugins-state.json` on macOS) — so the desktop app
  and the CLI open the catalogue on the same file.
- `Paths::under(root)` still puts it under the test's own folder, so the headless test never
  touches the user's home.
- `build` still hands `Paths::plugin_state_file` to the catalogue (one place decides): for the app
  that is the platform's path, for a test run the test's folder.
- `the_app_and_the_cli_share_one_plugin_ledger` pins the sharing property: `Paths::for_os` and
  `PluginDirs::for_os` must name the same file for the same environment (Linux with and without an
  absolute `XDG_CONFIG_HOME`, and macOS). It fails if the two rules ever drift apart.

## Follow-up 3 — the bundled compressor can be hosted and tuned

The sub-project's headline is "hosts the first-party compressor as an insert effect with live
parameter changes", and nobody could verify it: a dev build has no plugin bundle next to the
binary. `apps/desktop/tests/compressor.rs` closes that gap with a headless test that drives the
real thing through `Application::execute`: it packages the compressor the way `cargo xtask dist`
does (`cargo xtask package-plugins --out <temp>/plugins`, the pattern of
`crates/adapters/plugins/tests/real_helper.rs`), points the app at that folder and then lists the
plugin, installs and enables it, adds it to the master chain, reads its real parameters, changes
one and undoes the change as a single step.

Two small fixes in the composition root were needed for it, both in the crate that owns them:

1. **The scan helper is looked for one folder above the executable, too.** The helper ships next
   to the executable (`cargo xtask dist` puts it there), so that is the first place to look — but
   a cargo *test* binary lives in `<profile>/deps/` while the helper is in `<profile>/`. Without
   the second place the catalogue cannot scan a bundle and no plugin is ever listed.
2. **`Paths` gained `managed_plugins`.** The plugins the user installed live in the platform's own
   folder, because the CLI installs there too and the app must see them — so `Paths::for_os`
   leaves it to the platform (`None`). `Paths::under` puts them in the app's own folder instead,
   so that a test (and `--data-dir`) never writes into the user's home. Without it, installing the
   compressor in a test would copy the bundle into `~/.local/share/infamous-audio/plugins/`.

The test also records what the compressor's parameters really look like: nice_plug hands them to
CLAP **normalized** (0…1), and the plain value with its unit is in the text ("-24.0 dB"). The
values the application sends are therefore the normalized ones — the engine is the source of
truth, and the app's parameter panel converts them for the display.

The normalization happens in nice_plug's CLAP wrapper, not in the plugin SDK. The SDK's
`db_param`/`ratio_param`/… build the parameters with **plain** values and plain ranges
(`FloatRange::Linear { min, max }` in dB), which fixes how a plain value maps onto the normalized
one, but nice_plug reports every parameter to the host as `[0, 1]` (its own words: it does not use
the plugin's real minimum and maximum, because those would not scale with skewed ranges). The
engine copies the CLAP values as they are (`ClapControl::describe`), so `EffectParam` carries the
normalized numbers and the plain value in `text` — the threshold is `0.6` with the text
"-24.0 dB", and the value the project stores is the normalized one.

## Deviations from the plan (found while implementing)

The plan was written against an older tree. Everything below was adapted to the code as it is; the
snippets above are the code that was committed.

1. **`LoadedSettings.notice` is one `Option<String>`, not a list.** The plan's
   `notices.extend(loaded.notice)` cannot compile. The notice is pushed instead
   (`if let Some(notice) = loaded.notice { notices.push(notice) }`). `LoadedSettings::warnings` is a
   `Vec<SettingsWarning>` with `field: &'static str` and `message: String`, so a warning becomes
   `"{field}: {message}"`.
2. **The dependencies of the crate differ from the plan's list.** `infamous-adapter-mcp` is **not** a
   dependency: the diagnostics MCP server is a separate process (`infamous-audio mcp`), and nothing in
   this task speaks JSON-RPC. `infamous-dsp` is **not** a dependency either: the exporter passes the
   `FinalizeMode` of the job through without naming the type. `infamous-units` stays a normal
   dependency (the headless test uses `SampleRate`), `hound` and `tempfile` are dev-dependencies, and
   `infamous-application` is a dev-dependency with the `fakes` feature, as the plan says.
   The root `Cargo.toml` gained exactly one thing: the member `apps/desktop` (in `members` and in
   `default-members`).
3. **`default_settings_path` is not called.** The settings adapter's helper returns a `Result` and
   refuses an unknown platform; the desktop app does not need it, because `Paths` already holds the
   settings file's path and `FileSettings::new(paths.settings_file)` takes it directly. The rule
   "an unknown platform is refused, never guessed" is kept — but it is `PluginDirs::for_os` that
   enforces it in `build` (the app refuses to start), exactly as the CLI does. `Paths::for_os` stays
   a pure function (no file system access), so it does not refuse an unknown platform by itself.
4. **`Paths` keeps the plan's four fields and gains a fifth, `plugin_state_file`.** Tasks 27 and 28
   build `Options { paths: Paths::under(root), .. }` and `Paths::for_os(..)`, so the four fields stay
   where they are; the new one is where the plugin catalogue's crash ledger lives (see below).
   `Options` keeps its three fields.
5. **The plugin catalogue's crash ledger is the platform's own ledger — the one the CLI uses.**
   The plan had `PluginDirs::for_os` decide it, which is right: the ledger is **shared state
   between two binaries**. The desktop app and the CLI must open the catalogue on the same file,
   so both see the same crash suspects — the CLI's "this plugin crashed, confirm before enabling"
   flow needs the desktop app's suspects and the desktop app needs the CLI's — and the ledger is
   guarded by a lease per process (sub-project 2's I2), which is what lets a CLI command run beside
   a running app without turning its plugins into crash suspects. `Paths::for_os` therefore names
   the platform's ledger, `Paths::under` names the test's own folder (that is what keeps a headless
   test out of the user's home), and `build` hands `Paths::plugin_state_file` to the catalogue, so
   one place decides. The rule is duplicated in `Paths` (like the settings rule), and
   `the_app_and_the_cli_share_one_plugin_ledger` pins that `Paths` and `PluginDirs::for_os` never
   drift apart.
6. **The CLI's "the executable's own folder holds the manifest" rule lives in `bootstrap.rs`.**
   `Paths::for_os` computes `exe_dir/plugins` without touching the file system, so the fallback
   `cargo xtask dist` needs (the bundles and `manifest.json` next to the binaries) is applied by the
   private `bootstrap::bundled_dir(&paths)`.
7. **`tests/headless.rs` needs the repo's inner `#![allow(...)]`.** `clippy.toml` exempts `#[test]`
   functions, not the helpers of a `tests/*.rs` file, so the file starts with
   `#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]` — the idiom of
   `apps/cli/tests/mcp.rs`.
8. **The stray `Peak` import of the plan's test is gone** (it was never used), and
   `EngineTelemetry` is imported instead: `rt.telemetry.snapshot()` is a trait method.
9. **The headless test drives 16 more blocks before it reads the telemetry.** The first audible block
   is still in the voice's fade-in ramp, so the peak of that block alone is far below the steady
   level; the meters report the maximum since the last read, and the extra blocks make the
   assertion (`master.left > 0.1`) read the steady level (measured: > 0.45 for a 0.5-amplitude tone).
10. **The compile-fail test is a doc test.** The workspace has no `trybuild`; the repo's idiom for a
    compile-fail check is a `compile_fail` doc test, and the plan's snippet is used as it is. The
    `Runtime` is `!Send` because it holds an `Rc<dyn JobRunner>` (and the `Application`, whose
    pipeline is not `Send` either).
11. **The process-wide logging is no longer torn down by a single runtime.** The plan had
    `Runtime::shutdown` call `logging.shutdown()`, which closes the log files and sends every later
    log line to stderr (that is what the logging adapter's `close` does, and it offers no other way
    to close a file). With more than one runtime in one process — the headless test builds three —
    the first runtime that shut down sent the other two's log lines to stderr: about 110 JSON lines
    of noise per test run. The logging adapter was **not** changed. Instead the composition root
    keeps the ownership straight: the first runtime of the process installs its subscriber
    process-wide, a runtime that finds the global subscriber already taken keeps its own subscriber
    for its own thread (`tracing::dispatcher::set_default`), and the log files are closed when the
    last runtime of the process goes away (`Drop for Runtime`). The app itself (one runtime) behaves
    exactly as before: its subscriber is the process-wide one and its files are closed at exit.

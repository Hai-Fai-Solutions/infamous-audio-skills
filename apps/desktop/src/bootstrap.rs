//! The composition root: the application, the engine, the catalog and the jobs, wired together.
//!
//! [`build`] runs on the process **main thread** and the [`Runtime`] it returns stays there:
//! it owns the [`NativeEngine`], and a CLAP plugin instance must be created, used and
//! destroyed on one thread. The runtime is therefore deliberately `!Send` (it holds an `Rc`),
//! and the compile-fail doc test on [`Runtime`] pins that.
//!
//! The jobs run on worker threads (the jobs adapter owns them); the session stays on the main
//! thread and is fed the results by [`Runtime::drain_jobs`].

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Instant;

use anyhow::Context as _;
use infamous_adapter_audio_files::{FilePeakStore, FileStemImporter, SwitchableSourceStore};
use infamous_adapter_engine::{
    AudioBackend, ClapEffectResolver, CpalBackend, EffectRegistry, EngineConfig,
    EngineTelemetryHandle, FakeBackend, NativeEngine,
};
use infamous_adapter_jobs::ThreadJobRunner;
use infamous_adapter_legacy_import::FolderLegacyScanner;
use infamous_adapter_logging::{
    FileLogStore, LoggingConfig, LoggingRuntime, OtelMetrics, StaticFields,
};
use infamous_adapter_plugins::{
    CatalogConfig, FolderCatalog, MANIFEST_FILE, PluginDirs, ProcessScanner,
};
use infamous_adapter_settings::FileSettings;
use infamous_adapter_storage::FolderRepository;
use infamous_application::{
    AppError, Application, Clock, Command, DiagnosticsHandler, Event, JobId, JobRunner, JobSpec,
    LogSettings, Metrics, MetricsMiddleware, MixExporter, Pipeline, PluginHandler, PluginLocator,
    RouterHandler, SessionHandler, SettingsHandler, SourceOpener, StemImporter, TelemetrySnapshot,
    TracingMiddleware, WriteQueue,
};
use infamous_domain::AppSettings;

use crate::catalog::SharedCatalog;
use crate::export::OfflineMixExporter;
use crate::paths::Paths;
use crate::writer::ThreadWriter;

/// How the composition root is built.
pub struct Options {
    /// Where the app keeps its files.
    pub paths: Paths,
    /// Whether to drive the fake audio device instead of a real one.
    pub fake_audio: bool,
    /// Overrides the "load third-party plugins" setting; `None` keeps the stored one.
    pub allow_third_party_override: Option<bool>,
    /// The writer the app writes its files through.
    ///
    /// `None` gives the app a writer thread of its own. A test hands in a writer that
    /// is slow, to show that the tick does not wait for the disk.
    pub writer: Option<Arc<dyn WriteQueue>>,
}

/// The running application and everything the window needs.
///
/// The runtime is `!Send` on purpose: it owns the engine, whose CLAP plugin instances live
/// and die on the thread that created them (spec S5). It must therefore stay on the process
/// main thread.
///
/// ```compile_fail
/// fn needs_send<T: Send>() {}
/// needs_send::<infamous_desktop::bootstrap::Runtime>();
/// ```
pub struct Runtime {
    /// The application every command goes to.
    pub app: Application,
    /// The engine's read-only telemetry.
    pub telemetry: EngineTelemetryHandle,
    /// The settings the app started with.
    pub settings: AppSettings,
    /// What the user must know about the start-up (a damaged settings file, a replaced value).
    pub startup_notices: Vec<String>,
    /// Where the app keeps its files.
    pub paths: Paths,
    /// The plugin catalogue's crash ledger: the file the catalogue leases and writes.
    ///
    /// It is the platform's own ledger, the one the CLI uses as well, so both binaries see
    /// the same crash suspects. A test run that uses [`Paths::under`] puts it in the test's
    /// own folder, so the test never writes into the user's home.
    pub plugin_state_file: PathBuf,
    /// The fake audio device, when the app was built with one.
    pub fake_backend: Option<FakeBackend>,
    /// The pool the session's jobs run in.
    jobs: Rc<dyn JobRunner>,
    /// The plugin catalog.
    catalog: SharedCatalog,
    /// The logging system.
    logging: LoggingRuntime,
    /// The metrics the engine's health is recorded on.
    metrics: OtelMetrics,
    /// The writer the files of the app go through.
    ///
    /// The tick only arms a write; the writer carries it out on a thread of its own,
    /// because an `fsync` on a slow disk takes as long as it takes.
    writer: Arc<dyn WriteQueue>,
    /// The writer thread, when this runtime made one.
    ///
    /// It is joined when the runtime goes away: a thread that is left behind would keep
    /// the app from exiting. It is never read: it is held for its drop.
    _writer_thread: Option<ThreadWriter>,
    /// The guard that keeps this runtime's own subscriber installed for its thread, when
    /// the process-wide one was already taken. It is never read: it is held for its drop.
    _subscriber: Option<tracing::dispatcher::DefaultGuard>,
}

/// How many runtimes of this process are alive.
///
/// The process-wide logging belongs to the process, not to one runtime: it is closed when
/// the last runtime goes away. A runtime that only borrowed the global subscriber (a test
/// builds several) must not tear the logging down under the others.
static LIVE_RUNTIMES: AtomicUsize = AtomicUsize::new(0);

/// Serialises the decision "do I own the process-wide subscriber?".
static SUBSCRIBER: Mutex<()> = Mutex::new(());

/// Installs the subscriber: process-wide when this is the first runtime of the process,
/// for this runtime's own thread otherwise.
///
/// The first runtime of the process installs its subscriber process-wide, so the engine,
/// the jobs and the adapters log into the same files. A runtime that finds the global
/// subscriber already taken — another runtime of the process owns it, and that one may
/// already have closed its files — keeps its own subscriber for its own thread, so its
/// log lines land in its own log directory instead of on stderr.
///
/// The returned guard keeps that thread-local subscriber installed for as long as the
/// runtime lives; it is `None` when the subscriber went in process-wide.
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

/// The handles the engine and the session share.
struct Parts {
    /// The pool the jobs run in.
    jobs: Rc<dyn JobRunner>,
    /// The importer that copies files into the project folder.
    importer: Arc<dyn StemImporter>,
    /// The exporter that renders the mix.
    exporter: Arc<dyn MixExporter>,
    /// The source store the session points at the open project's `cache/` folder.
    store: SwitchableSourceStore,
    /// The plugin catalog.
    catalog: SharedCatalog,
    /// The settings file.
    file: FileSettings,
    /// The logging system.
    logging: LoggingRuntime,
    /// The settings the app starts with.
    settings: AppSettings,
}

/// Monotonic clock for durations.
struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> Instant {
        Instant::now()
    }
}

/// The file name of the scan helper on this platform.
fn helper_file_name() -> String {
    format!("infamous-plugin-scan{}", std::env::consts::EXE_SUFFIX)
}

/// Where the scan helper is.
///
/// The helper ships next to the executable — `cargo xtask dist` puts it there — so that is
/// the first place to look. A cargo *test* binary lives in `<profile>/deps/` while the
/// helper is in `<profile>/`, so the folder above is the second place: without it a test
/// could not host a real plugin.
fn scan_helper(exe_dir: &Path) -> PathBuf {
    let beside = exe_dir.join(helper_file_name());
    if beside.is_file() {
        return beside;
    }
    exe_dir
        .parent()
        .map_or_else(|| beside.clone(), |parent| parent.join(helper_file_name()))
}

/// Where the first-party bundles are.
///
/// The rule is the CLI's: the bundles live in `<exe_dir>/plugins/`, but the layout
/// `cargo xtask dist` leaves in `target/<profile>/` puts them and their `manifest.json` next
/// to the binaries, so the executable's own folder wins when it holds the manifest.
fn bundled_dir(paths: &Paths) -> PathBuf {
    let shipped = &paths.bundled_plugins;
    if shipped.is_dir() {
        return shipped.clone();
    }
    if let Some(parent) = shipped.parent()
        && parent.join(MANIFEST_FILE).is_file()
    {
        return parent.to_path_buf();
    }
    shipped.clone()
}

/// Builds the whole application.
///
/// This must run on the process main thread, and the returned [`Runtime`] must stay there.
pub fn build(options: Options) -> anyhow::Result<Runtime> {
    let Options {
        paths,
        fake_audio,
        allow_third_party_override,
        writer,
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

    // Logging, exactly as the CLI wires it.
    let (dispatch, logging) = infamous_adapter_logging::build(&LoggingConfig::new(
        LogSettings::with_directory(paths.log_dir.clone()),
        StaticFields::new(uuid::Uuid::new_v4().to_string(), env!("CARGO_PKG_VERSION")),
    ))?;
    let subscriber = install(dispatch);

    // One catalog for the plugin handler and for the engine's plugin resolver.
    let exe_dir = std::env::current_exe()
        .context("cannot determine where this executable lives")?
        .parent()
        .map(Path::to_path_buf)
        .context("the executable path has no parent directory")?;
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .filter(|path| !path.as_os_str().is_empty())
        .context("cannot determine the home directory (HOME is not set)")?;
    // `PluginDirs::for_os` refuses an operating system it has no folders for: the app does
    // not start there, the way the CLI does.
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
    // user's home.
    dirs.state_file = paths.plugin_state_file.clone();
    // The plugins the user installed live in the platform's own folder, so the app sees
    // the ones the CLI installed. A test — and `--data-dir` — keeps them in its own folder,
    // so that it never writes into the user's home.
    if let Some(managed) = &paths.managed_plugins {
        dirs.managed = managed.clone();
    }
    let catalog = SharedCatalog(Arc::new(FolderCatalog::open(
        CatalogConfig {
            bundled_dir: bundled_dir(&paths),
            dirs,
            allow_third_party: settings.plugins.allow_third_party,
        },
        Box::new(ProcessScanner::new(scan_helper(&exe_dir))),
    )?));
    let locator: Arc<dyn PluginLocator> = Arc::new(catalog.clone());

    // The engine's effects: the built-in ones and the CLAP ones.
    let mut registry = EffectRegistry::with_builtin();
    registry.register_resolver(
        "clap:",
        Arc::new(ClapEffectResolver::new(Arc::clone(&locator))),
    );
    // One opener for the engine's lifetime; the session points it at the open project's
    // `cache/` folder (spec S20).
    let store = SwitchableSourceStore::new();
    let opener: Arc<dyn SourceOpener> = Arc::new(store.clone());
    let config = EngineConfig {
        buffer_frames: settings.audio.buffer_frames,
        device: settings.audio.device.clone(),
        ..EngineConfig::default()
    };

    let jobs: Rc<dyn JobRunner> = Rc::new(ThreadJobRunner::new(ThreadJobRunner::default_workers()));
    let importer: Arc<dyn StemImporter> = Arc::new(FileStemImporter::new());
    let exporter: Arc<dyn MixExporter> = Arc::new(OfflineMixExporter::new(locator));

    let parts = Parts {
        jobs: Rc::clone(&jobs),
        importer,
        exporter,
        store,
        catalog: catalog.clone(),
        file,
        logging: logging.clone(),
        settings: settings.clone(),
    };

    // The writer: the files the app produces are written on a thread of its own, so the
    // tick of the window never waits for an `fsync`.
    let (writer, writer_thread) = match writer {
        Some(writer) => (writer, None),
        None => {
            let thread = ThreadWriter::new();
            let queue = thread.queue();
            (queue, Some(thread))
        }
    };

    let (app, telemetry, metrics, fake_backend) = if fake_audio {
        let backend = FakeBackend::new(vec![48_000], 48_000);
        let (app, telemetry, metrics) = assemble(
            backend.clone(),
            config,
            registry,
            opener,
            &parts,
            Arc::clone(&writer),
        );
        (app, telemetry, metrics, Some(backend))
    } else {
        let (app, telemetry, metrics) = assemble(
            CpalBackend::default(),
            config,
            registry,
            opener,
            &parts,
            Arc::clone(&writer),
        );
        (app, telemetry, metrics, None)
    };

    let runtime = Runtime {
        app,
        telemetry,
        settings,
        startup_notices: notices,
        plugin_state_file: paths.plugin_state_file.clone(),
        paths,
        fake_backend,
        jobs,
        catalog,
        logging,
        metrics,
        writer,
        _writer_thread: writer_thread,
        _subscriber: subscriber,
    }; // The runtime is alive: the last one out closes the process-wide logging.
    LIVE_RUNTIMES.fetch_add(1, Ordering::SeqCst);
    Ok(runtime)
}

/// Builds the application around an engine with the given backend.
fn assemble<B: AudioBackend + 'static>(
    backend: B,
    config: EngineConfig,
    registry: EffectRegistry,
    opener: Arc<dyn SourceOpener>,
    parts: &Parts,
    writer: Arc<dyn WriteQueue>,
) -> (Application, EngineTelemetryHandle, OtelMetrics) {
    // The engine is created here, on the main thread: its CLAP plugin instances belong to
    // this thread for their whole life.
    let engine = NativeEngine::new(config, Arc::new(registry), opener, backend);
    let telemetry = engine.telemetry();
    let session = SessionHandler::new(engine)
        .with_repository(Box::new(
            FolderRepository::new(env!("CARGO_PKG_VERSION")).with_writer(writer),
        ))
        .with_cache_location(Arc::new(parts.store.clone()))
        .with_jobs(Rc::clone(&parts.jobs), Arc::clone(&parts.importer))
        .with_exporter(Arc::clone(&parts.exporter))
        // The waveform peaks are built and stored by the store on the job's worker
        // threads; it receives the open project's `cache/` folder with every call.
        .with_peaks(Arc::new(FilePeakStore::new()))
        .with_legacy(Box::new(FolderLegacyScanner::new()));
    // One metrics port for the whole runtime: the middleware counts the commands, and the
    // pump records the engine's health on the same instruments.
    let metrics = OtelMetrics::new(parts.logging.meter());
    let pipeline = Pipeline::new(RouterHandler::new(
        DiagnosticsHandler::new(parts.logging.clone(), FileLogStore),
        session,
        PluginHandler::new(parts.catalog.clone()),
        SettingsHandler::new(parts.file.clone(), parts.settings.clone()),
    ))
    .with(TracingMiddleware::new(SystemClock))
    .with(MetricsMiddleware::new(metrics.clone(), SystemClock));
    (Application::new(pipeline), telemetry, metrics)
}

impl Runtime {
    /// Runs one command; on error nothing changed.
    pub fn execute(&mut self, command: Command) -> Result<Vec<Event>, AppError> {
        self.app.execute(command)
    }

    /// Takes the results of the finished jobs and hands them to the session.
    ///
    /// The pump calls this on the main thread: it never blocks, because the runner's `poll`
    /// only takes what has already arrived.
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

    /// Hands a job to the pool and returns its id.
    ///
    /// The job runs on a worker thread; nothing waits for it (spec S12). The session
    /// submits its own jobs; this is for the work that does not belong to the open
    /// project.
    pub fn submit_job(&self, spec: JobSpec) -> JobId {
        self.jobs.submit(spec)
    }

    /// Records the engine's health on the metrics port.
    ///
    /// The pump calls this once a second, with the snapshot it just read.
    pub fn record_health(&mut self, snapshot: &TelemetrySnapshot) {
        self.metrics.record_engine(&snapshot.health);
    }

    /// The writer the files of the app go through.
    ///
    /// The pump hands the writes to it and goes on: the write is carried out on a
    /// thread of its own, because an `fsync` on a slow disk takes as long as it takes.
    pub fn writer(&self) -> &Arc<dyn WriteQueue> {
        &self.writer
    }

    /// Releases the catalog's claim on the plugin state.
    ///
    /// The log files are closed when the last runtime of the process goes away (see
    /// [`Drop`]), so a runtime that only borrowed the process-wide logging never tears it
    /// down under the others.
    pub fn shutdown(self) {
        self.catalog.0.shutdown();
    }
}

impl Drop for Runtime {
    fn drop(&mut self) {
        // The process-wide logging belongs to the process, not to one runtime: the last
        // runtime to go away closes it. The logging adapter's `close` sends the output to
        // stderr afterwards, so a runtime that closed it while another one was still
        // running would send that one's log lines to stderr.
        if LIVE_RUNTIMES.fetch_sub(1, Ordering::SeqCst) == 1 {
            self.logging.shutdown();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The helper ships next to the executable; a cargo test binary lives in
    /// `<profile>/deps/` while the helper is in `<profile>/`.
    #[test]
    fn the_scan_helper_is_looked_for_next_to_the_executable_and_one_folder_above() {
        let dir = tempfile::tempdir().unwrap();
        let exe_dir = dir.path().join("profile/deps");
        std::fs::create_dir_all(&exe_dir).unwrap();

        // Nothing there yet: the folder above is the place to look.
        assert_eq!(
            scan_helper(&exe_dir),
            dir.path().join("profile").join(helper_file_name())
        );

        // The helper beside the executable wins.
        let beside = exe_dir.join(helper_file_name());
        std::fs::write(&beside, b"").unwrap();
        assert_eq!(scan_helper(&exe_dir), beside);
    }
}

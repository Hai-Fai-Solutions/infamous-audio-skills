//! Logging adapter: a `tracing` subscriber that writes JSON Lines files with the schema of
//! architecture spec section 3.2, applies `LogSettings` at runtime and answers log queries.

mod filter;
mod json_layer;
mod metrics;
mod store;
mod telemetry;
mod writer;

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use infamous_application::{LogControl, LogSettings, PortError, SettingsError};
use serde_json::{Map, Value};
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::{EnvFilter, Registry, reload};

pub use json_layer::SCHEMA_VERSION;
pub use metrics::OtelMetrics;
pub use store::FileLogStore;
pub use telemetry::TelemetrySettings;
pub use writer::{FILE_PREFIX, FILE_SUFFIX, LoggingStatus};

use filter::directives;
use json_layer::JsonLinesLayer;
use writer::SwitchableWriter;

/// Fields written on every log line (spec section 3.2).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StaticFields {
    session_id: String,
    service_version: String,
}

impl StaticFields {
    /// Fields for one process run.
    pub fn new(session_id: impl Into<String>, service_version: impl Into<String>) -> Self {
        Self {
            session_id: session_id.into(),
            service_version: service_version.into(),
        }
    }

    fn to_map(&self) -> Map<String, Value> {
        let mut map = Map::new();
        map.insert("log.schema_version".into(), Value::from(SCHEMA_VERSION));
        map.insert("service.name".into(), Value::from("infamous-audio"));
        map.insert(
            "service.version".into(),
            Value::from(self.service_version.clone()),
        );
        map.insert("session.id".into(), Value::from(self.session_id.clone()));
        map.insert("os.type".into(), Value::from(std::env::consts::OS));
        map
    }
}

/// Everything needed to start logging.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoggingConfig {
    /// Initial log settings.
    pub settings: LogSettings,
    /// Per-process fields.
    pub fields: StaticFields,
    /// OTLP export (default: disabled).
    pub telemetry: TelemetrySettings,
}

impl LoggingConfig {
    /// Configuration with OTLP export disabled.
    pub fn new(settings: LogSettings, fields: StaticFields) -> Self {
        Self {
            settings,
            fields,
            telemetry: TelemetrySettings::default(),
        }
    }

    /// Replaces the OTLP export settings.
    #[must_use]
    pub fn with_telemetry(mut self, telemetry: TelemetrySettings) -> Self {
        self.telemetry = telemetry;
        self
    }
}

/// Why logging could not start.
#[derive(Debug, thiserror::Error)]
pub enum LoggingError {
    /// The initial settings are invalid.
    #[error("invalid log settings")]
    InvalidSettings(#[from] SettingsError),
    /// The filter directives were rejected.
    #[error("invalid log filter: {0}")]
    Filter(String),
    /// The OTLP exporters could not be created.
    #[error("cannot start telemetry export: {0}")]
    Telemetry(String),
}

struct Inner {
    settings: Mutex<LogSettings>,
    filter: reload::Handle<EnvFilter, Registry>,
    writer: SwitchableWriter,
    status: Mutex<LoggingStatus>,
    providers: telemetry::Providers,
}

/// Handle to the running logging system; implements the `LogControl` port.
#[derive(Clone)]
pub struct LoggingRuntime {
    inner: Arc<Inner>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Builds the subscriber. The caller installs the returned `Dispatch` (globally in apps,
/// scoped in tests) and keeps the runtime to change settings and to shut down.
pub fn build(config: &LoggingConfig) -> Result<(tracing::Dispatch, LoggingRuntime), LoggingError> {
    use tracing_subscriber::Layer as _;
    config.settings.validate()?;
    let filter = EnvFilter::try_new(directives(&config.settings))
        .map_err(|e| LoggingError::Filter(e.to_string()))?;
    let (filter_layer, filter_handle) = reload::Layer::new(filter);
    let (writer, status) =
        SwitchableWriter::open(&config.settings.directory, config.settings.retention_days);
    let providers = telemetry::Providers::start(&config.telemetry, &config.fields.service_version)
        .map_err(LoggingError::Telemetry)?;
    let trace_layer = providers
        .tracer()
        .map(|tracer| tracing_opentelemetry::layer().with_tracer(tracer));
    let log_layer = providers.logger.as_ref().map(|logger| {
        opentelemetry_appender_tracing::layer::OpenTelemetryTracingBridge::new(logger).with_filter(
            tracing_subscriber::filter::filter_fn(|meta| {
                !telemetry::is_telemetry_internal(meta.target())
            }),
        )
    });
    let subscriber = Registry::default()
        .with(filter_layer)
        .with(JsonLinesLayer::new(writer.clone(), config.fields.to_map()))
        .with(trace_layer)
        .with(log_layer);
    let runtime = LoggingRuntime {
        inner: Arc::new(Inner {
            settings: Mutex::new(config.settings.clone()),
            filter: filter_handle,
            writer,
            status: Mutex::new(status),
            providers,
        }),
    };
    Ok((tracing::Dispatch::new(subscriber), runtime))
}

impl LoggingRuntime {
    /// Where output currently goes.
    pub fn status(&self) -> LoggingStatus {
        lock(&self.inner.status).clone()
    }

    /// Meter for application metrics; exports only when OTLP metrics are enabled.
    pub fn meter(&self) -> opentelemetry::metrics::Meter {
        use opentelemetry::metrics::MeterProvider as _;
        self.inner.providers.meter.meter("infamous-audio")
    }

    /// Flushes and closes the log file and stops telemetry export. Call before exit.
    pub fn shutdown(&self) {
        self.inner.providers.shutdown();
        self.inner.writer.close();
    }
}

impl LogControl for LoggingRuntime {
    fn current(&self) -> LogSettings {
        lock(&self.inner.settings).clone()
    }

    /// Applies `settings` all or nothing: when the directory cannot be used, the error is
    /// returned and the filter, the settings and the status stay as they were. A degraded
    /// logger retries its directory on every apply.
    fn apply(&self, settings: &LogSettings) -> Result<(), PortError> {
        let filter =
            EnvFilter::try_new(directives(settings)).map_err(|e| PortError(e.to_string()))?;
        let mut current = lock(&self.inner.settings);
        let mut status = lock(&self.inner.status);
        let degraded = matches!(*status, LoggingStatus::Degraded { .. });
        if current.directory != settings.directory
            || current.retention_days != settings.retention_days
            || degraded
        {
            self.inner
                .writer
                .try_switch_to(&settings.directory, settings.retention_days)
                .map_err(PortError)?;
            *status = LoggingStatus::Writing(settings.directory.clone());
        }
        self.inner
            .filter
            .reload(filter)
            .map_err(|e| PortError(e.to_string()))?;
        *current = settings.clone();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use infamous_application::{LogControl, LogLevel, LogSettings};
    use std::path::Path;

    fn config(dir: &Path) -> LoggingConfig {
        LoggingConfig::new(
            LogSettings::with_directory(dir.to_path_buf()),
            StaticFields::new("session-1", "0.11.0"),
        )
    }

    fn lines(dir: &Path) -> Vec<serde_json::Value> {
        let mut out = Vec::new();
        let mut files: Vec<_> = std::fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect();
        files.sort();
        for file in files {
            for line in std::fs::read_to_string(file).unwrap().lines() {
                out.push(serde_json::from_str(line).unwrap());
            }
        }
        out
    }

    #[test]
    fn writes_one_json_line_per_event_with_the_schema_fields() {
        let dir = tempfile::tempdir().unwrap();
        let (dispatch, runtime) = build(&config(dir.path())).unwrap();
        tracing::dispatcher::with_default(&dispatch, || {
            let span =
                tracing::info_span!("command", command.id = 4_u64, command.kind = "QueryLogs");
            let _entered = span.enter();
            tracing::info!(outcome = "ok", "command finished");
        });
        runtime.shutdown();
        let lines = lines(dir.path());
        assert_eq!(lines.len(), 1);
        let line = &lines[0];
        assert_eq!(line["log.schema_version"], 1);
        assert_eq!(line["service.name"], "infamous-audio");
        assert_eq!(line["service.version"], "0.11.0");
        assert_eq!(line["session.id"], "session-1");
        assert_eq!(line["os.type"], std::env::consts::OS);
        assert_eq!(line["level"], "info");
        assert_eq!(line["message"], "command finished");
        assert_eq!(line["outcome"], "ok");
        assert_eq!(line["command.id"], 4);
        assert_eq!(line["command.kind"], "QueryLogs");
        let timestamp = line["timestamp"].as_str().unwrap();
        assert!(
            time::OffsetDateTime::parse(timestamp, &time::format_description::well_known::Rfc3339)
                .is_ok()
        );
        assert_eq!(line["trace_id"].as_str().unwrap().len(), 32);
        assert_eq!(line["span_id"].as_str().unwrap().len(), 16);
    }

    #[test]
    fn event_fields_cannot_overwrite_core_keys() {
        let dir = tempfile::tempdir().unwrap();
        let (dispatch, runtime) = build(&config(dir.path())).unwrap();
        tracing::dispatcher::with_default(&dispatch, || {
            tracing::info!(level = "hijack", timestamp = "forged", "real message");
        });
        runtime.shutdown();
        let lines = lines(dir.path());
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0]["level"], "info");
        assert_eq!(lines[0]["message"], "real message");
        assert_ne!(lines[0]["timestamp"], "forged");
    }

    #[test]
    fn events_in_one_root_span_share_a_trace_id() {
        let dir = tempfile::tempdir().unwrap();
        let (dispatch, runtime) = build(&config(dir.path())).unwrap();
        tracing::dispatcher::with_default(&dispatch, || {
            for _ in 0..2 {
                let root = tracing::info_span!("command");
                let _r = root.enter();
                tracing::info!("first");
                let child = tracing::info_span!("job");
                let _c = child.enter();
                tracing::info!("second");
            }
        });
        runtime.shutdown();
        let lines = lines(dir.path());
        assert_eq!(lines.len(), 4);
        assert_eq!(lines[0]["trace_id"], lines[1]["trace_id"]);
        assert_ne!(lines[0]["span_id"], lines[1]["span_id"]);
        assert_ne!(lines[0]["trace_id"], lines[2]["trace_id"]);
    }

    #[test]
    fn level_changes_apply_at_runtime() {
        let dir = tempfile::tempdir().unwrap();
        let mut cfg = config(dir.path());
        cfg.settings.level = LogLevel::Warn;
        let (dispatch, runtime) = build(&cfg).unwrap();
        tracing::dispatcher::with_default(&dispatch, || {
            tracing::info!("hidden");
            runtime
                .apply(&LogSettings {
                    level: LogLevel::Info,
                    ..cfg.settings.clone()
                })
                .unwrap();
            tracing::info!("visible");
        });
        runtime.shutdown();
        let messages: Vec<_> = lines(dir.path())
            .iter()
            .map(|l| l["message"].clone())
            .collect();
        assert_eq!(messages, ["visible"]);
        assert_eq!(runtime.current().level, LogLevel::Info);
    }

    #[test]
    fn disabled_logging_writes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let mut cfg = config(dir.path());
        cfg.settings.enabled = false;
        let (dispatch, runtime) = build(&cfg).unwrap();
        tracing::dispatcher::with_default(&dispatch, || tracing::error!("not written"));
        runtime.shutdown();
        assert!(lines(dir.path()).is_empty());
    }

    #[test]
    fn directory_changes_apply_at_runtime() {
        let first = tempfile::tempdir().unwrap();
        let second = tempfile::tempdir().unwrap();
        let cfg = config(first.path());
        let (dispatch, runtime) = build(&cfg).unwrap();
        tracing::dispatcher::with_default(&dispatch, || {
            tracing::info!("one");
            runtime
                .apply(&LogSettings {
                    directory: second.path().to_path_buf(),
                    ..cfg.settings.clone()
                })
                .unwrap();
            tracing::info!("two");
        });
        runtime.shutdown();
        assert_eq!(lines(first.path())[0]["message"], "one");
        assert_eq!(lines(second.path())[0]["message"], "two");
        assert_eq!(
            runtime.status(),
            LoggingStatus::Writing(second.path().to_path_buf())
        );
    }

    #[test]
    fn apply_with_unusable_directory_fails_and_keeps_logging() {
        let first = tempfile::tempdir().unwrap();
        let other = tempfile::tempdir().unwrap();
        let blocker = other.path().join("a-file");
        std::fs::write(&blocker, b"x").unwrap();
        let cfg = config(first.path());
        let (dispatch, runtime) = build(&cfg).unwrap();
        let rejected = LogSettings {
            directory: blocker.clone(),
            ..cfg.settings.clone()
        };
        tracing::dispatcher::with_default(&dispatch, || {
            tracing::info!("before");
            assert!(runtime.apply(&rejected).is_err());
            assert_eq!(runtime.current(), cfg.settings);
            assert_eq!(
                runtime.status(),
                LoggingStatus::Writing(first.path().to_path_buf())
            );
            tracing::info!("after");
        });
        runtime.shutdown();
        let messages: Vec<_> = lines(first.path())
            .iter()
            .map(|l| l["message"].clone())
            .collect();
        assert_eq!(messages, ["before", "after"]);
    }

    #[test]
    fn apply_retries_a_degraded_directory() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("logs");
        std::fs::write(&target, b"x").unwrap();
        let cfg = LoggingConfig::new(
            LogSettings::with_directory(target.clone()),
            StaticFields::new("session-1", "0.11.0"),
        );
        let (dispatch, runtime) = build(&cfg).unwrap();
        assert!(matches!(runtime.status(), LoggingStatus::Degraded { .. }));
        std::fs::remove_file(&target).unwrap();
        runtime.apply(&cfg.settings).unwrap();
        assert_eq!(runtime.status(), LoggingStatus::Writing(target.clone()));
        tracing::dispatcher::with_default(&dispatch, || tracing::info!("retried"));
        runtime.shutdown();
        assert_eq!(lines(&target)[0]["message"], "retried");
    }

    #[test]
    fn unwritable_directory_degrades_to_stderr() {
        let dir = tempfile::tempdir().unwrap();
        let blocker = dir.path().join("not-a-directory");
        std::fs::write(&blocker, b"x").unwrap();
        let (dispatch, runtime) = build(&config(&blocker)).unwrap();
        tracing::dispatcher::with_default(&dispatch, || tracing::info!("still running"));
        runtime.shutdown();
        assert!(matches!(runtime.status(), LoggingStatus::Degraded { .. }));
    }

    #[test]
    fn invalid_settings_are_rejected_at_build() {
        let mut cfg = config(Path::new("/tmp"));
        cfg.settings.retention_days = 0;
        assert!(matches!(build(&cfg), Err(LoggingError::InvalidSettings(_))));
    }

    struct AlwaysFails;
    impl infamous_application::CommandHandler for AlwaysFails {
        fn handle(
            &mut self,
            _: infamous_application::CommandId,
            _: &infamous_application::Command,
        ) -> Result<Vec<infamous_application::Event>, infamous_application::AppError> {
            Err(infamous_application::AppError::Port {
                port: "Test",
                message: "boom".into(),
            })
        }
    }

    struct SystemClock;
    impl infamous_application::Clock for SystemClock {
        fn now(&self) -> std::time::Instant {
            std::time::Instant::now()
        }
    }

    #[test]
    fn warn_lines_keep_command_context_at_warn_level() {
        let dir = tempfile::tempdir().unwrap();
        let mut cfg = config(dir.path());
        cfg.settings.level = LogLevel::Warn;
        let (dispatch, runtime) = build(&cfg).unwrap();
        tracing::dispatcher::with_default(&dispatch, || {
            let mut pipeline = infamous_application::Pipeline::new(AlwaysFails)
                .with(infamous_application::TracingMiddleware::new(SystemClock));
            let _ = pipeline.dispatch(
                infamous_application::CommandId(5),
                &infamous_application::Command::GetLogSettings,
            );
        });
        runtime.shutdown();
        let lines = lines(dir.path());
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0]["level"], "warn");
        assert_eq!(lines[0]["command.id"], 5);
        assert_eq!(lines[0]["command.kind"], "GetLogSettings");
        assert_eq!(lines[0]["trace_id"].as_str().unwrap().len(), 32);
        assert!(lines[0]["duration_ms"].is_u64());
    }
}

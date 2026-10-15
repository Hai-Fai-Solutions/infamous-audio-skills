//! Opt-in OTLP export of traces, metrics and logs (spec section 3.3). Off by default; nothing
//! leaves the machine unless `TelemetrySettings::enabled` is true.

use opentelemetry::KeyValue;
use opentelemetry::trace::TracerProvider as _;
use opentelemetry_otlp::{LogExporter, MetricExporter, SpanExporter, WithExportConfig};
use opentelemetry_sdk::Resource;
use opentelemetry_sdk::logs::SdkLoggerProvider;
use opentelemetry_sdk::metrics::{PeriodicReader, SdkMeterProvider};
use opentelemetry_sdk::trace::SdkTracerProvider;
use std::time::Duration;

/// Upper bound for one export request and for each provider shutdown, so an unresponsive
/// collector cannot stall the process.
const EXPORT_TIMEOUT: Duration = Duration::from_secs(2);

/// OTLP export configuration, applied at startup.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TelemetrySettings {
    /// Master switch; default off.
    pub enabled: bool,
    /// OTLP/HTTP base endpoint, e.g. `http://localhost:4318`.
    pub endpoint: String,
    /// Export traces.
    pub traces: bool,
    /// Export metrics.
    pub metrics: bool,
    /// Export logs.
    pub logs: bool,
}

impl Default for TelemetrySettings {
    fn default() -> Self {
        Self {
            enabled: false,
            endpoint: "http://localhost:4318".into(),
            traces: true,
            metrics: true,
            logs: true,
        }
    }
}

/// The OTel providers of one process.
pub(crate) struct Providers {
    pub tracer: Option<SdkTracerProvider>,
    pub meter: SdkMeterProvider,
    pub logger: Option<SdkLoggerProvider>,
}

impl Providers {
    /// Creates providers; when disabled only a local, non-exporting meter provider exists.
    pub fn start(settings: &TelemetrySettings, service_version: &str) -> Result<Self, String> {
        let resource = Resource::builder()
            .with_service_name("infamous-audio")
            .with_attribute(KeyValue::new("service.version", service_version.to_owned()))
            .build();
        if !settings.enabled {
            return Ok(Self {
                tracer: None,
                meter: SdkMeterProvider::builder().with_resource(resource).build(),
                logger: None,
            });
        }
        let base = settings.endpoint.trim_end_matches('/');
        let tracer = if settings.traces {
            let exporter = SpanExporter::builder()
                .with_http()
                .with_endpoint(format!("{base}/v1/traces"))
                .with_timeout(EXPORT_TIMEOUT)
                .build()
                .map_err(|e| e.to_string())?;
            Some(
                SdkTracerProvider::builder()
                    .with_resource(resource.clone())
                    .with_batch_exporter(exporter)
                    .build(),
            )
        } else {
            None
        };
        let meter = if settings.metrics {
            let exporter = MetricExporter::builder()
                .with_http()
                .with_endpoint(format!("{base}/v1/metrics"))
                .with_timeout(EXPORT_TIMEOUT)
                .build()
                .map_err(|e| e.to_string())?;
            SdkMeterProvider::builder()
                .with_resource(resource.clone())
                .with_reader(PeriodicReader::builder(exporter).build())
                .build()
        } else {
            SdkMeterProvider::builder()
                .with_resource(resource.clone())
                .build()
        };
        let logger = if settings.logs {
            let exporter = LogExporter::builder()
                .with_http()
                .with_endpoint(format!("{base}/v1/logs"))
                .with_timeout(EXPORT_TIMEOUT)
                .build()
                .map_err(|e| e.to_string())?;
            Some(
                SdkLoggerProvider::builder()
                    .with_resource(resource)
                    .with_batch_exporter(exporter)
                    .build(),
            )
        } else {
            None
        };
        Ok(Self {
            tracer,
            meter,
            logger,
        })
    }

    /// Tracer for the `tracing-opentelemetry` layer, if traces are exported.
    pub fn tracer(&self) -> Option<opentelemetry_sdk::trace::Tracer> {
        self.tracer.as_ref().map(|p| p.tracer("infamous-audio"))
    }

    /// Flushes and stops every provider, each for at most `EXPORT_TIMEOUT`. Export errors are
    /// ignored: shutdown must not hang or fail because a collector is unreachable.
    pub fn shutdown(&self) {
        if let Some(tracer) = &self.tracer {
            let _ = tracer.shutdown_with_timeout(EXPORT_TIMEOUT);
        }
        let _ = self.meter.shutdown_with_timeout(EXPORT_TIMEOUT);
        if let Some(logger) = &self.logger {
            let _ = logger.shutdown_with_timeout(EXPORT_TIMEOUT);
        }
    }
}

/// True for targets of the telemetry stack itself; their events must not be exported, or
/// exporting would generate events that are exported again.
pub(crate) fn is_telemetry_internal(target: &str) -> bool {
    ["opentelemetry", "reqwest", "hyper", "h2", "tower"]
        .iter()
        .any(|p| target.starts_with(p))
}

#[cfg(test)]
mod tests {
    use crate::{LoggingConfig, StaticFields, TelemetrySettings, build};
    use infamous_application::LogSettings;
    use std::time::{Duration, Instant};

    fn config(dir: &std::path::Path, telemetry: TelemetrySettings) -> LoggingConfig {
        LoggingConfig::new(
            LogSettings::with_directory(dir.to_path_buf()),
            StaticFields::new("s", "0.0.0"),
        )
        .with_telemetry(telemetry)
    }

    #[test]
    fn telemetry_is_off_by_default() {
        let t = TelemetrySettings::default();
        assert!(!t.enabled);
        assert_eq!(t.endpoint, "http://localhost:4318");
        assert!(t.traces && t.metrics && t.logs);
    }

    #[test]
    fn disabled_telemetry_still_provides_a_working_meter() {
        let dir = tempfile::tempdir().unwrap();
        let (_dispatch, runtime) =
            build(&config(dir.path(), TelemetrySettings::default())).unwrap();
        runtime.meter().u64_counter("probe").build().add(1, &[]);
        runtime.shutdown();
    }

    #[test]
    fn unreachable_collector_does_not_block_shutdown() {
        let dir = tempfile::tempdir().unwrap();
        // Accepts TCP connections into the backlog but never answers: a silent collector.
        let silent = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = silent.local_addr().unwrap().port();
        let telemetry = TelemetrySettings {
            enabled: true,
            endpoint: format!("http://127.0.0.1:{port}"),
            ..TelemetrySettings::default()
        };
        let (dispatch, runtime) = build(&config(dir.path(), telemetry)).unwrap();
        let started = Instant::now();
        tracing::dispatcher::with_default(&dispatch, || {
            let span = tracing::info_span!("command", command.id = 1_u64);
            let _e = span.enter();
            tracing::info!("exported nowhere");
        });
        runtime.shutdown();
        let elapsed = started.elapsed();
        println!("silent collector shutdown took {elapsed:?}");
        drop(silent);
        assert!(elapsed < Duration::from_secs(10), "took {elapsed:?}");
    }
}

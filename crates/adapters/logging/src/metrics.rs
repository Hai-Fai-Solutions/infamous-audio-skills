//! `Metrics` port implemented with OpenTelemetry instruments (spec section 3.3).

use std::time::Duration;

use infamous_application::{EngineHealth, Metrics, Outcome};
use opentelemetry::KeyValue;
use opentelemetry::metrics::{Counter, Gauge, Histogram, Meter};

/// Records command metrics as `command.count` and `command.duration` (seconds), and the
/// engine's health as `audio.*` gauges.
#[derive(Clone)]
pub struct OtelMetrics {
    count: Counter<u64>,
    duration: Histogram<f64>,
    dsp_load: Gauge<f64>,
    xruns: Gauge<u64>,
    underruns: Gauge<u64>,
    read_errors: Gauge<u64>,
    plugin_failures: Gauge<u64>,
    buffer_frames: Gauge<u64>,
    sample_rate: Gauge<u64>,
    resampling: Gauge<u64>,
}

impl OtelMetrics {
    /// Instruments created from `meter`.
    pub fn new(meter: Meter) -> Self {
        Self {
            count: meter
                .u64_counter("command.count")
                .with_description("Executed commands")
                .build(),
            duration: meter
                .f64_histogram("command.duration")
                .with_unit("s")
                .with_description("Command execution time")
                .build(),
            dsp_load: meter.f64_gauge("audio.dsp_load").build(),
            xruns: meter.u64_gauge("audio.xruns").build(),
            underruns: meter.u64_gauge("audio.underruns").build(),
            read_errors: meter.u64_gauge("audio.read_errors").build(),
            plugin_failures: meter.u64_gauge("audio.plugin_failures").build(),
            buffer_frames: meter.u64_gauge("audio.buffer_frames").build(),
            sample_rate: meter.u64_gauge("audio.sample_rate").build(),
            resampling: meter.u64_gauge("audio.resampling").build(),
        }
    }
}

impl Metrics for OtelMetrics {
    fn record_command(&self, kind: &'static str, outcome: Outcome, duration: Duration) {
        let attributes = [
            KeyValue::new("command.kind", kind),
            KeyValue::new("outcome", outcome.as_str()),
        ];
        self.count.add(1, &attributes);
        self.duration.record(duration.as_secs_f64(), &attributes);
    }

    fn record_engine(&self, health: &EngineHealth) {
        self.dsp_load.record(f64::from(health.dsp_load), &[]);
        self.xruns.record(health.xruns, &[]);
        self.plugin_failures.record(health.plugin_failures, &[]);
        self.underruns.record(health.underruns, &[]);
        self.read_errors.record(health.read_errors, &[]);
        self.buffer_frames
            .record(u64::from(health.buffer_frames), &[]);
        self.sample_rate
            .record(u64::from(health.sample_rate.0), &[]);
        self.resampling.record(u64::from(health.resampling), &[]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use infamous_application::{Metrics, Outcome};
    use opentelemetry::metrics::MeterProvider;
    use opentelemetry_sdk::metrics::{InMemoryMetricExporter, PeriodicReader, SdkMeterProvider};
    use std::time::Duration;

    #[test]
    fn records_command_count_and_duration() {
        let exporter = InMemoryMetricExporter::default();
        let provider = SdkMeterProvider::builder()
            .with_reader(PeriodicReader::builder(exporter.clone()).build())
            .build();
        let metrics = OtelMetrics::new(provider.meter("test"));
        metrics.record_command("GetLogSettings", Outcome::Ok, Duration::from_millis(5));
        provider.force_flush().unwrap();
        let names: Vec<String> = exporter
            .get_finished_metrics()
            .unwrap()
            .iter()
            .flat_map(|rm| rm.scope_metrics())
            .flat_map(|sm| sm.metrics())
            .map(|m| m.name().to_owned())
            .collect();
        assert!(names.contains(&"command.count".to_owned()), "{names:?}");
        assert!(names.contains(&"command.duration".to_owned()), "{names:?}");
    }

    #[test]
    fn engine_health_is_recorded_as_gauges() {
        use infamous_application::EngineHealth;
        use infamous_units::{FrameCount, SampleRate};
        let exporter = InMemoryMetricExporter::default();
        let provider = SdkMeterProvider::builder()
            .with_reader(PeriodicReader::builder(exporter.clone()).build())
            .build();
        let metrics = OtelMetrics::new(provider.meter("test"));
        metrics.record_engine(&EngineHealth {
            dsp_load: 0.25,
            xruns: 2,
            underruns: 1,
            read_errors: 3,
            plugin_failures: 4,
            sample_rate: SampleRate(48_000),
            buffer_frames: 256,
            resampling: true,
            playing: true,
            position: FrameCount(10),
        });
        provider.force_flush().unwrap();
        let names: Vec<String> = exporter
            .get_finished_metrics()
            .unwrap()
            .iter()
            .flat_map(|rm| rm.scope_metrics())
            .flat_map(|sm| sm.metrics())
            .map(|m| m.name().to_owned())
            .collect();
        for expected in [
            "audio.dsp_load",
            "audio.xruns",
            "audio.underruns",
            "audio.read_errors",
            "audio.plugin_failures",
            "audio.resampling",
        ] {
            assert!(
                names.contains(&expected.to_owned()),
                "{expected} missing in {names:?}"
            );
        }
    }
}

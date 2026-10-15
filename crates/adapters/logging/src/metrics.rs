//! `Metrics` port implemented with OpenTelemetry instruments (spec section 3.3).

use std::time::Duration;

use infamous_application::{Metrics, Outcome};
use opentelemetry::KeyValue;
use opentelemetry::metrics::{Counter, Histogram, Meter};

/// Records command metrics as `command.count` and `command.duration` (seconds).
#[derive(Clone)]
pub struct OtelMetrics {
    count: Counter<u64>,
    duration: Histogram<f64>,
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
}

//! Samples the engine's health for the metrics port.

use crate::engine_ports::AudioEngine;
use crate::ports::Metrics;

/// Reports one health snapshot; composition roots call this periodically (about once a second).
pub fn report_engine_health(engine: &dyn AudioEngine, metrics: &dyn Metrics) {
    metrics.record_engine(&engine.health());
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fakes::{FakeEngine, RecordingMetrics};

    #[test]
    fn the_engine_health_reaches_the_metrics_port() {
        let engine = FakeEngine::new();
        let metrics = RecordingMetrics::default();
        report_engine_health(&engine, &metrics);
        let records = metrics.engine_records();
        assert_eq!(records.len(), 1);
        assert_eq!(records[0], engine.health());
    }
}

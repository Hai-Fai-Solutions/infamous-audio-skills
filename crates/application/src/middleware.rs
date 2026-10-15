//! Standard middleware: tracing spans and metrics for every command (spec section 3.1).

use crate::{AppError, Clock, Command, CommandId, Event, Metrics, Middleware, Next, Outcome};

/// Runs each command inside a `command` span carrying `command.id` and `command.kind`, and logs
/// its outcome. Every log line written while the command runs inherits these fields.
#[derive(Debug, Clone, Copy, Default)]
pub struct TracingMiddleware;

impl Middleware for TracingMiddleware {
    fn handle(
        &mut self,
        id: CommandId,
        command: &Command,
        next: Next<'_>,
    ) -> Result<Vec<Event>, AppError> {
        // ERROR level: the span is recorded whenever logging is on, so every line of a command carries its id.
        let span =
            tracing::error_span!("command", command.id = id.0, command.kind = command.kind());
        let _entered = span.enter();
        let result = next.run(id, command);
        match &result {
            Ok(events) => tracing::info!(outcome = "ok", events = events.len(), "command finished"),
            Err(error) => tracing::warn!(outcome = "error", error = %error, "command failed"),
        }
        result
    }
}

/// Records `command.count` and `command.duration` for every command.
pub struct MetricsMiddleware<M, C> {
    metrics: M,
    clock: C,
}

impl<M: Metrics, C: Clock> MetricsMiddleware<M, C> {
    /// Middleware reporting to `metrics`, timing with `clock`.
    pub fn new(metrics: M, clock: C) -> Self {
        Self { metrics, clock }
    }
}

impl<M: Metrics, C: Clock> Middleware for MetricsMiddleware<M, C> {
    fn handle(
        &mut self,
        id: CommandId,
        command: &Command,
        next: Next<'_>,
    ) -> Result<Vec<Event>, AppError> {
        let started = self.clock.now();
        let result = next.run(id, command);
        let duration = self.clock.now().saturating_duration_since(started);
        let outcome = if result.is_ok() {
            Outcome::Ok
        } else {
            Outcome::Error
        };
        self.metrics
            .record_command(command.kind(), outcome, duration);
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fakes::{FakeClock, RecordingMetrics};
    use crate::{AppError, Command, CommandHandler, CommandId, Event, Outcome, Pipeline};
    use std::io::Write;
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    struct Succeed;
    impl CommandHandler for Succeed {
        fn handle(&mut self, _: CommandId, _: &Command) -> Result<Vec<Event>, AppError> {
            Ok(vec![])
        }
    }

    struct Fail;
    impl CommandHandler for Fail {
        fn handle(&mut self, _: CommandId, _: &Command) -> Result<Vec<Event>, AppError> {
            Err(AppError::Port {
                port: "Test",
                message: "boom".into(),
            })
        }
    }

    struct Slow(FakeClock);
    impl CommandHandler for Slow {
        fn handle(&mut self, _: CommandId, _: &Command) -> Result<Vec<Event>, AppError> {
            self.0.advance(Duration::from_millis(5));
            Ok(vec![])
        }
    }

    #[derive(Clone, Default)]
    struct Buffer(Arc<Mutex<Vec<u8>>>);
    impl Write for Buffer {
        fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(data);
            Ok(data.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    fn captured_lines(run: impl FnOnce()) -> Vec<serde_json::Value> {
        let buffer = Buffer::default();
        let writer = buffer.clone();
        let subscriber = tracing_subscriber::fmt()
            .json()
            .with_writer(move || writer.clone())
            .finish();
        tracing::subscriber::with_default(subscriber, run);
        let bytes = buffer.0.lock().unwrap().clone();
        String::from_utf8(bytes)
            .unwrap()
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect()
    }

    #[test]
    fn tracing_middleware_logs_inside_a_command_span() {
        let lines = captured_lines(|| {
            Pipeline::new(Succeed)
                .with(TracingMiddleware)
                .dispatch(CommandId(9), &Command::GetLogSettings)
                .unwrap();
        });
        let line = lines.last().unwrap();
        assert_eq!(line["span"]["name"], "command");
        assert_eq!(line["span"]["command.id"], 9);
        assert_eq!(line["span"]["command.kind"], "GetLogSettings");
        assert_eq!(line["fields"]["outcome"], "ok");
    }

    #[test]
    fn tracing_middleware_logs_failures_as_warnings_and_passes_the_error_on() {
        let mut result = None;
        let lines = captured_lines(|| {
            result = Some(
                Pipeline::new(Fail)
                    .with(TracingMiddleware)
                    .dispatch(CommandId(1), &Command::GetLogSettings),
            );
        });
        assert!(result.unwrap().is_err());
        let line = lines.last().unwrap();
        assert_eq!(line["level"], "WARN");
        assert_eq!(line["fields"]["outcome"], "error");
        assert_eq!(line["fields"]["error"], "Test failed: boom");
    }

    #[test]
    fn metrics_middleware_records_kind_outcome_and_duration() {
        let clock = FakeClock::new();
        let metrics = RecordingMetrics::default();
        let mut pipeline =
            Pipeline::new(Slow(clock.clone())).with(MetricsMiddleware::new(metrics.clone(), clock));
        pipeline
            .dispatch(CommandId(1), &Command::GetLogSettings)
            .unwrap();
        assert_eq!(
            metrics.calls(),
            vec![("GetLogSettings", Outcome::Ok, Duration::from_millis(5))]
        );
    }

    #[test]
    fn metrics_middleware_records_failures() {
        let metrics = RecordingMetrics::default();
        let mut pipeline =
            Pipeline::new(Fail).with(MetricsMiddleware::new(metrics.clone(), FakeClock::new()));
        assert!(
            pipeline
                .dispatch(CommandId(1), &Command::GetLogSettings)
                .is_err()
        );
        assert_eq!(
            metrics.calls(),
            vec![("GetLogSettings", Outcome::Error, Duration::ZERO)]
        );
    }
}

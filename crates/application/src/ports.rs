//! Ports: what the application needs from the outside world. Adapters implement them;
//! composition roots inject them through constructors.

use std::path::Path;
use std::time::{Duration, Instant};

use crate::diagnostics::{LogQuery, LogQueryResult, LogSettings};
use crate::engine_ports::EngineHealth;

/// Error reported by an adapter.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct PortError(pub String);

/// Reads and changes the active logging configuration.
pub trait LogControl {
    /// Settings currently in effect.
    fn current(&self) -> LogSettings;
    /// Applies validated settings; on error the previous settings stay active.
    fn apply(&self, settings: &LogSettings) -> Result<(), PortError>;
}

/// Reads stored log records.
pub trait LogStore {
    /// Runs `query` over the log files in `directory`.
    fn query(&self, directory: &Path, query: &LogQuery) -> Result<LogQueryResult, PortError>;
}

/// Whether a command succeeded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// Returned `Ok`.
    Ok,
    /// Returned `Err`.
    Error,
}

impl Outcome {
    /// Lowercase name used as a metric attribute.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ok => "ok",
            Self::Error => "error",
        }
    }
}

/// Records application metrics (spec section 3.3).
pub trait Metrics {
    /// One finished command.
    fn record_command(&self, kind: &'static str, outcome: Outcome, duration: Duration);

    /// A health snapshot of the audio engine (sampled periodically by the composition root).
    fn record_engine(&self, _health: &EngineHealth) {}
}

/// Monotonic time source; injected so durations are testable.
pub trait Clock {
    /// Current instant.
    fn now(&self) -> Instant;
}

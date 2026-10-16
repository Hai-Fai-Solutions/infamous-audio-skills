//! Events: what happened as a result of a command. The UI updates only from events.

use infamous_domain::{LoopRegion, StemId, StemMix};
use infamous_units::FrameCount;

use crate::diagnostics::{LogQueryResult, LogSettings};
use crate::engine_ports::EngineHealth;

/// Outcome notifications emitted by command handlers.
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    /// Answer to `GetLogSettings`.
    LogSettingsReported(LogSettings),
    /// New log settings are active.
    LogSettingsChanged(LogSettings),
    /// Answer to `QueryLogs`.
    LogsQueried(LogQueryResult),
    /// The graph was loaded.
    GraphLoaded {
        /// Number of stems.
        stems: usize,
    },
    /// A stem's mix state changed.
    MixChanged {
        /// The stem.
        stem: StemId,
        /// Its new mix state.
        mix: StemMix,
    },
    /// Playback started.
    Played,
    /// Playback paused.
    Paused,
    /// The transport moved.
    Sought(FrameCount),
    /// The loop region changed.
    LoopChanged(Option<LoopRegion>),
    /// The safety limiter was switched.
    SafetyLimiterChanged(bool),
    /// Answer to `GetEngineHealth`.
    EngineHealthReported(EngineHealth),
}

//! Events: what happened as a result of a command. The UI updates only from events.

use crate::diagnostics::{LogQueryResult, LogSettings};

/// Outcome notifications emitted by command handlers.
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    /// Answer to `GetLogSettings`.
    LogSettingsReported(LogSettings),
    /// New log settings are active.
    LogSettingsChanged(LogSettings),
    /// Answer to `QueryLogs`.
    LogsQueried(LogQueryResult),
}

//! Diagnostics vocabulary: log levels, log settings and log queries (spec section 3).

use std::collections::BTreeMap;
use std::fmt;
use std::path::PathBuf;

/// Severity of a log event, ordered from least to most severe.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum LogLevel {
    /// Very detailed tracing.
    Trace,
    /// Debugging detail.
    Debug,
    /// Normal operation.
    Info,
    /// Something unexpected that the program handled.
    Warn,
    /// A failure.
    Error,
}

impl LogLevel {
    /// Lowercase name, as used in settings files and log files.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Trace => "trace",
            Self::Debug => "debug",
            Self::Info => "info",
            Self::Warn => "warn",
            Self::Error => "error",
        }
    }

    /// Parses a level name, ignoring ASCII case.
    pub fn parse(text: &str) -> Option<Self> {
        match text.to_ascii_lowercase().as_str() {
            "trace" => Some(Self::Trace),
            "debug" => Some(Self::Debug),
            "info" => Some(Self::Info),
            "warn" => Some(Self::Warn),
            "error" => Some(Self::Error),
            _ => None,
        }
    }
}

impl fmt::Display for LogLevel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // `pad` honours width and alignment, e.g. `{:<5}` in the CLI output.
        f.pad(self.as_str())
    }
}

/// Logging configuration, changeable at runtime through `SetLogSettings`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogSettings {
    /// When false, nothing is logged.
    pub enabled: bool,
    /// Global minimum level.
    pub level: LogLevel,
    /// Per-module minimum levels; keys are `tracing` target prefixes such as
    /// `infamous_adapter_engine`.
    pub module_levels: BTreeMap<String, LogLevel>,
    /// Absolute directory for the log files.
    pub directory: PathBuf,
    /// Number of daily log files to keep.
    pub retention_days: u32,
}

impl LogSettings {
    /// Daily files kept by default.
    pub const DEFAULT_RETENTION_DAYS: u32 = 7;
    /// Upper bound for `retention_days`.
    pub const MAX_RETENTION_DAYS: u32 = 365;

    /// Default settings writing to `directory`.
    pub fn with_directory(directory: PathBuf) -> Self {
        Self {
            enabled: true,
            level: LogLevel::Info,
            module_levels: BTreeMap::new(),
            directory,
            retention_days: Self::DEFAULT_RETENTION_DAYS,
        }
    }

    /// Checks the settings before they are applied.
    pub fn validate(&self) -> Result<(), SettingsError> {
        if !self.directory.is_absolute() {
            return Err(SettingsError::DirectoryNotAbsolute(self.directory.clone()));
        }
        if !(1..=Self::MAX_RETENTION_DAYS).contains(&self.retention_days) {
            return Err(SettingsError::RetentionOutOfRange(self.retention_days));
        }
        if let Some(bad) = self.module_levels.keys().find(|m| !is_valid_module(m)) {
            return Err(SettingsError::InvalidModule(bad.clone()));
        }
        Ok(())
    }
}

fn is_valid_module(name: &str) -> bool {
    !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == ':')
}

/// Why log settings were rejected.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SettingsError {
    /// The directory is relative.
    #[error("log directory must be an absolute path: {0}")]
    DirectoryNotAbsolute(PathBuf),
    /// Retention outside 1..=365.
    #[error("retention must be between 1 and 365 days, got {0}")]
    RetentionOutOfRange(u32),
    /// A module name that cannot be used as a filter target.
    #[error("invalid module name {0:?}: use lowercase letters, digits, '_' and '::'")]
    InvalidModule(String),
}

/// A filter over stored log records.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogQuery {
    /// Only records at or after this time (Unix milliseconds).
    pub since_unix_ms: Option<i64>,
    /// Only records at or above this level.
    pub min_level: Option<LogLevel>,
    /// Only records whose target starts with this prefix.
    pub target_prefix: Option<String>,
    /// Only records whose message contains this text.
    pub text: Option<String>,
    /// Only records written while this command ran.
    pub command_id: Option<u64>,
    /// Only records of this process run.
    pub session_id: Option<String>,
    /// Maximum number of records returned; the newest matches win.
    pub limit: usize,
}

impl LogQuery {
    /// Limit used by [`LogQuery::recent`].
    pub const DEFAULT_LIMIT: usize = 100;
    /// Largest allowed limit.
    pub const MAX_LIMIT: usize = 10_000;

    /// The newest [`Self::DEFAULT_LIMIT`] records, unfiltered.
    pub fn recent() -> Self {
        Self {
            since_unix_ms: None,
            min_level: None,
            target_prefix: None,
            text: None,
            command_id: None,
            session_id: None,
            limit: Self::DEFAULT_LIMIT,
        }
    }

    /// Checks the query before it runs.
    pub fn validate(&self) -> Result<(), QueryError> {
        if !(1..=Self::MAX_LIMIT).contains(&self.limit) {
            return Err(QueryError::LimitOutOfRange(self.limit));
        }
        Ok(())
    }

    /// Whether `record` passes every filter of this query.
    pub fn matches(&self, record: &LogRecord) -> bool {
        self.since_unix_ms
            .is_none_or(|since| record.timestamp_unix_ms >= since)
            && self.min_level.is_none_or(|level| record.level >= level)
            && self
                .target_prefix
                .as_deref()
                .is_none_or(|p| record.target.starts_with(p))
            && self
                .text
                .as_deref()
                .is_none_or(|t| record.message.contains(t))
            && self
                .command_id
                .is_none_or(|id| record.command_id == Some(id))
            && self
                .session_id
                .as_deref()
                .is_none_or(|s| record.session_id.as_deref() == Some(s))
    }
}

/// Why a log query was rejected.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum QueryError {
    /// Limit outside 1..=10 000.
    #[error("limit must be between 1 and 10000, got {0}")]
    LimitOutOfRange(usize),
}

/// One stored log event.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogRecord {
    /// Event time (Unix milliseconds).
    pub timestamp_unix_ms: i64,
    /// Severity.
    pub level: LogLevel,
    /// `tracing` target (module path).
    pub target: String,
    /// Human-readable message.
    pub message: String,
    /// Command whose span the event was written in.
    pub command_id: Option<u64>,
    /// Process run that wrote the record (`session.id`).
    pub session_id: Option<String>,
    /// All other fields, rendered as text.
    pub fields: BTreeMap<String, String>,
}

/// Result of a log query.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LogQueryResult {
    /// Matching records, oldest first.
    pub records: Vec<LogRecord>,
    /// Lines that could not be parsed.
    pub skipped_lines: usize,
    /// True when more records matched than `limit` allowed.
    pub truncated: bool,
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn settings() -> LogSettings {
        LogSettings::with_directory(PathBuf::from("/tmp/logs"))
    }

    fn record(
        level: LogLevel,
        target: &str,
        message: &str,
        command_id: Option<u64>,
        ts: i64,
    ) -> LogRecord {
        LogRecord {
            timestamp_unix_ms: ts,
            level,
            target: target.to_owned(),
            message: message.to_owned(),
            command_id,
            session_id: None,
            fields: BTreeMap::new(),
        }
    }

    #[test]
    fn defaults_match_the_spec() {
        let s = settings();
        assert!(s.enabled);
        assert_eq!(s.level, LogLevel::Info);
        assert!(s.module_levels.is_empty());
        assert_eq!(s.retention_days, 7);
        assert_eq!(s.validate(), Ok(()));
    }

    #[test]
    fn relative_directory_is_rejected() {
        let s = LogSettings::with_directory(PathBuf::from("logs"));
        assert_eq!(
            s.validate(),
            Err(SettingsError::DirectoryNotAbsolute(PathBuf::from("logs")))
        );
    }

    #[test]
    fn retention_must_be_between_1_and_365() {
        for days in [0, 366] {
            let s = LogSettings {
                retention_days: days,
                ..settings()
            };
            assert_eq!(s.validate(), Err(SettingsError::RetentionOutOfRange(days)));
        }
        assert_eq!(
            LogSettings {
                retention_days: 365,
                ..settings()
            }
            .validate(),
            Ok(())
        );
    }

    #[test]
    fn module_names_must_be_filter_safe() {
        for bad in ["", "Engine", "engine=debug", "a b", "x,y"] {
            let mut s = settings();
            s.module_levels.insert(bad.to_owned(), LogLevel::Debug);
            assert_eq!(
                s.validate(),
                Err(SettingsError::InvalidModule(bad.to_owned())),
                "{bad:?}"
            );
        }
        let mut s = settings();
        s.module_levels.insert(
            "infamous_application::middleware".to_owned(),
            LogLevel::Debug,
        );
        assert_eq!(s.validate(), Ok(()));
    }

    #[test]
    fn levels_order_from_trace_to_error_and_round_trip_as_text() {
        assert!(LogLevel::Trace < LogLevel::Debug && LogLevel::Warn < LogLevel::Error);
        for level in [
            LogLevel::Trace,
            LogLevel::Debug,
            LogLevel::Info,
            LogLevel::Warn,
            LogLevel::Error,
        ] {
            assert_eq!(LogLevel::parse(level.as_str()), Some(level));
            assert_eq!(level.to_string(), level.as_str());
        }
        assert_eq!(LogLevel::parse("INFO"), Some(LogLevel::Info));
        assert_eq!(LogLevel::parse("loud"), None);
    }

    #[test]
    fn query_limit_must_be_between_1_and_max() {
        assert_eq!(LogQuery::recent().validate(), Ok(()));
        for limit in [0, LogQuery::MAX_LIMIT + 1] {
            let q = LogQuery {
                limit,
                ..LogQuery::recent()
            };
            assert_eq!(q.validate(), Err(QueryError::LimitOutOfRange(limit)));
        }
    }

    #[test]
    fn query_matches_combine_all_filters() {
        let mut r = record(
            LogLevel::Warn,
            "infamous_application::middleware",
            "command failed",
            Some(7),
            1_000,
        );
        r.session_id = Some("run-a".to_owned());
        assert!(LogQuery::recent().matches(&r));
        assert!(
            LogQuery {
                session_id: Some("run-a".into()),
                ..LogQuery::recent()
            }
            .matches(&r)
        );
        assert!(
            !LogQuery {
                session_id: Some("run-b".into()),
                ..LogQuery::recent()
            }
            .matches(&r)
        );
        assert!(
            LogQuery {
                min_level: Some(LogLevel::Warn),
                ..LogQuery::recent()
            }
            .matches(&r)
        );
        assert!(
            !LogQuery {
                min_level: Some(LogLevel::Error),
                ..LogQuery::recent()
            }
            .matches(&r)
        );
        assert!(
            LogQuery {
                target_prefix: Some("infamous_application".into()),
                ..LogQuery::recent()
            }
            .matches(&r)
        );
        assert!(
            !LogQuery {
                target_prefix: Some("infamous_adapter".into()),
                ..LogQuery::recent()
            }
            .matches(&r)
        );
        assert!(
            LogQuery {
                text: Some("failed".into()),
                ..LogQuery::recent()
            }
            .matches(&r)
        );
        assert!(
            !LogQuery {
                text: Some("ok".into()),
                ..LogQuery::recent()
            }
            .matches(&r)
        );
        assert!(
            LogQuery {
                command_id: Some(7),
                ..LogQuery::recent()
            }
            .matches(&r)
        );
        assert!(
            !LogQuery {
                command_id: Some(8),
                ..LogQuery::recent()
            }
            .matches(&r)
        );
        assert!(
            LogQuery {
                since_unix_ms: Some(1_000),
                ..LogQuery::recent()
            }
            .matches(&r)
        );
        assert!(
            !LogQuery {
                since_unix_ms: Some(1_001),
                ..LogQuery::recent()
            }
            .matches(&r)
        );
    }
}

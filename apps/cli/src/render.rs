//! Terminal output of log records.

use infamous_application::LogRecord;
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

/// RFC 3339 time of a record, or the raw milliseconds if out of range.
fn timestamp(record: &LogRecord) -> String {
    OffsetDateTime::from_unix_timestamp_nanos(i128::from(record.timestamp_unix_ms) * 1_000_000)
        .ok()
        .and_then(|t| t.format(&Rfc3339).ok())
        .unwrap_or_else(|| record.timestamp_unix_ms.to_string())
}

/// Fields that repeat on every line of one process run; the human output leaves them out.
/// The JSON output keeps them.
const PER_PROCESS_FIELDS: [&str; 7] = [
    "log.schema_version",
    "service.name",
    "service.version",
    "session.id",
    "os.type",
    "trace_id",
    "span_id",
];

/// One readable line per record.
pub fn human(record: &LogRecord) -> String {
    let mut line = format!(
        "{} {:<5} {}: {}",
        timestamp(record),
        record.level,
        record.target,
        record.message
    );
    if let Some(id) = record.command_id {
        line.push_str(&format!(" [command {id}]"));
    }
    if let Some(session) = &record.session_id {
        let short: String = session.chars().take(8).collect();
        line.push_str(&format!(" [session {short}]"));
    }
    for (key, value) in &record.fields {
        if !PER_PROCESS_FIELDS.contains(&key.as_str()) {
            line.push_str(&format!(" {key}={value}"));
        }
    }
    line
}

/// One JSON object per record, for scripts and AI tools.
pub fn json(record: &LogRecord) -> String {
    serde_json::json!({
        "timestamp": timestamp(record),
        "level": record.level.as_str(),
        "target": record.target,
        "message": record.message,
        "command_id": record.command_id,
        "session_id": record.session_id,
        "fields": record.fields,
    })
    .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use infamous_application::{LogLevel, LogRecord};
    use std::collections::BTreeMap;

    fn record() -> LogRecord {
        let mut fields = BTreeMap::new();
        fields.insert("command.kind".to_owned(), "QueryLogs".to_owned());
        LogRecord {
            timestamp_unix_ms: 1_760_522_400_000,
            level: LogLevel::Warn,
            target: "infamous_application".into(),
            message: "command failed".into(),
            command_id: Some(3),
            session_id: None,
            fields,
        }
    }

    #[test]
    fn human_line_shows_time_level_target_message_and_command() {
        assert_eq!(
            human(&record()),
            "2025-10-15T10:00:00Z warn  infamous_application: command failed [command 3] command.kind=QueryLogs"
        );
    }

    #[test]
    fn human_line_hides_per_process_fields() {
        let mut noisy = record();
        for key in [
            "log.schema_version",
            "service.name",
            "service.version",
            "session.id",
            "os.type",
            "trace_id",
            "span_id",
        ] {
            noisy.fields.insert(key.to_owned(), "x".to_owned());
        }
        assert_eq!(
            human(&noisy),
            "2025-10-15T10:00:00Z warn  infamous_application: command failed [command 3] command.kind=QueryLogs"
        );
    }

    #[test]
    fn human_line_shows_the_first_eight_characters_of_the_session() {
        let mut with_session = record();
        with_session.session_id = Some("0123456789abcdef".to_owned());
        assert_eq!(
            human(&with_session),
            "2025-10-15T10:00:00Z warn  infamous_application: command failed [command 3] [session 01234567] command.kind=QueryLogs"
        );
    }

    #[test]
    fn json_line_round_trips_the_record() {
        let mut with_session = record();
        with_session.session_id = Some("run-a".to_owned());
        let value: serde_json::Value = serde_json::from_str(&json(&with_session)).unwrap();
        assert_eq!(value["level"], "warn");
        assert_eq!(value["command_id"], 3);
        assert_eq!(value["session_id"], "run-a");
        assert_eq!(value["fields"]["command.kind"], "QueryLogs");
        let without: serde_json::Value = serde_json::from_str(&json(&record())).unwrap();
        assert!(without["session_id"].is_null());
    }
}

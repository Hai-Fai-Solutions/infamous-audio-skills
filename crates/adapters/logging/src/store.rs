//! Reads JSON Lines log files back into `LogRecord`s (the `LogStore` port).

use std::collections::{BTreeMap, VecDeque};
use std::fs::File;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};

use infamous_application::{LogLevel, LogQuery, LogQueryResult, LogRecord, LogStore, PortError};
use serde_json::{Map, Value};
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

use crate::{FILE_PREFIX, FILE_SUFFIX};

/// Fields mapped to `LogRecord` members instead of `fields`.
const KNOWN_FIELDS: [&str; 6] = [
    "timestamp",
    "level",
    "target",
    "message",
    "command.id",
    "session.id",
];

/// `LogStore` over the daily log files written by this adapter.
#[derive(Debug, Clone, Copy, Default)]
pub struct FileLogStore;

impl LogStore for FileLogStore {
    fn query(&self, directory: &Path, query: &LogQuery) -> Result<LogQueryResult, PortError> {
        if query.limit == 0 {
            return Ok(LogQueryResult::default());
        }
        let mut window: VecDeque<LogRecord> = VecDeque::new();
        let mut matched = 0_usize;
        let mut skipped = 0_usize;
        for path in log_files(directory)? {
            let file = File::open(&path)
                .map_err(|e| PortError(format!("cannot read {}: {e}", path.display())))?;
            for line in BufReader::new(file).lines() {
                let Ok(line) = line else {
                    skipped += 1;
                    continue;
                };
                if line.trim().is_empty() {
                    continue;
                }
                let Some(record) = parse_record(&line) else {
                    skipped += 1;
                    continue;
                };
                if query.matches(&record) {
                    matched += 1;
                    if window.len() == query.limit {
                        window.pop_front();
                    }
                    window.push_back(record);
                }
            }
        }
        Ok(LogQueryResult {
            records: window.into(),
            skipped_lines: skipped,
            truncated: matched > query.limit,
        })
    }
}

fn log_files(directory: &Path) -> Result<Vec<PathBuf>, PortError> {
    let entries = match std::fs::read_dir(directory) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => {
            return Err(PortError(format!(
                "cannot list {}: {e}",
                directory.display()
            )));
        }
    };
    let prefix = format!("{FILE_PREFIX}.");
    let suffix = format!(".{FILE_SUFFIX}");
    let mut files: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with(&prefix) && n.ends_with(&suffix))
        })
        .collect();
    files.sort();
    Ok(files)
}

fn parse_record(line: &str) -> Option<LogRecord> {
    let object: Map<String, Value> = serde_json::from_str(line).ok()?;
    let timestamp = OffsetDateTime::parse(object.get("timestamp")?.as_str()?, &Rfc3339).ok()?;
    let timestamp_unix_ms = i64::try_from(timestamp.unix_timestamp_nanos() / 1_000_000).ok()?;
    let level = LogLevel::parse(object.get("level")?.as_str()?)?;
    let target = object.get("target")?.as_str()?.to_owned();
    let message = object
        .get("message")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    let command_id = object.get("command.id").and_then(Value::as_u64);
    let session_id = object
        .get("session.id")
        .and_then(Value::as_str)
        .map(str::to_owned);
    let fields: BTreeMap<String, String> = object
        .iter()
        .filter(|(key, _)| !KNOWN_FIELDS.contains(&key.as_str()))
        .map(|(key, value)| {
            (
                key.clone(),
                value
                    .as_str()
                    .map_or_else(|| value.to_string(), str::to_owned),
            )
        })
        .collect();
    Some(LogRecord {
        timestamp_unix_ms,
        level,
        target,
        message,
        command_id,
        session_id,
        fields,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use infamous_application::{LogLevel, LogQuery, LogStore};
    use std::path::Path;

    fn line(ts: &str, level: &str, target: &str, message: &str, command_id: Option<u64>) -> String {
        let mut v = serde_json::json!({
            "timestamp": ts, "level": level, "target": target, "message": message, "outcome": "ok"
        });
        if let Some(id) = command_id {
            v["command.id"] = serde_json::json!(id);
        }
        v.to_string()
    }

    fn write(dir: &Path, name: &str, lines: &[String]) {
        std::fs::write(dir.join(name), lines.join("\n") + "\n").unwrap();
    }

    #[test]
    fn reads_files_in_date_order_and_parses_records() {
        let dir = tempfile::tempdir().unwrap();
        write(
            dir.path(),
            "infamous.2026-10-15.jsonl",
            &[line("2026-10-15T10:00:00Z", "info", "a", "later", Some(2))],
        );
        write(
            dir.path(),
            "infamous.2026-10-14.jsonl",
            &[line("2026-10-14T10:00:00Z", "warn", "a", "earlier", None)],
        );
        write(dir.path(), "unrelated.txt", &["not a log".to_owned()]);
        let result = FileLogStore.query(dir.path(), &LogQuery::recent()).unwrap();
        let messages: Vec<_> = result.records.iter().map(|r| r.message.as_str()).collect();
        assert_eq!(messages, ["earlier", "later"]);
        let later = &result.records[1];
        assert_eq!(later.level, LogLevel::Info);
        assert_eq!(later.command_id, Some(2));
        assert_eq!(later.timestamp_unix_ms, 1_792_058_400_000);
        assert_eq!(later.fields.get("outcome").map(String::as_str), Some("ok"));
        assert_eq!(result.skipped_lines, 0);
    }

    #[test]
    fn session_id_is_parsed_into_the_record_and_is_not_a_field() {
        let dir = tempfile::tempdir().unwrap();
        write(
            dir.path(),
            "infamous.2026-10-15.jsonl",
            &[
                r#"{"timestamp":"2026-10-15T10:00:00Z","level":"info","target":"a","message":"m","session.id":"run-a","command.id":1}"#.to_owned(),
                line("2026-10-15T10:00:01Z", "info", "a", "no session", None),
            ],
        );
        let result = FileLogStore.query(dir.path(), &LogQuery::recent()).unwrap();
        assert_eq!(result.records[0].session_id.as_deref(), Some("run-a"));
        assert_eq!(result.records[1].session_id, None);
        assert!(!result.records[0].fields.contains_key("session.id"));
        let only_run_a = LogQuery {
            session_id: Some("run-a".into()),
            ..LogQuery::recent()
        };
        let filtered = FileLogStore.query(dir.path(), &only_run_a).unwrap();
        assert_eq!(filtered.records.len(), 1);
    }

    #[test]
    fn applies_the_query_filters() {
        let dir = tempfile::tempdir().unwrap();
        write(
            dir.path(),
            "infamous.2026-10-15.jsonl",
            &[
                line(
                    "2026-10-15T10:00:00Z",
                    "info",
                    "infamous_application",
                    "command finished",
                    Some(1),
                ),
                line(
                    "2026-10-15T10:00:01Z",
                    "warn",
                    "infamous_application",
                    "command failed",
                    Some(2),
                ),
            ],
        );
        let query = LogQuery {
            min_level: Some(LogLevel::Warn),
            ..LogQuery::recent()
        };
        let result = FileLogStore.query(dir.path(), &query).unwrap();
        assert_eq!(result.records.len(), 1);
        assert_eq!(result.records[0].command_id, Some(2));
    }

    #[test]
    fn skips_and_counts_malformed_lines() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), "infamous.2026-10-15.jsonl", &[
            line("2026-10-15T10:00:00Z", "info", "a", "good", None),
            "{not json".to_owned(),
            r#"{"timestamp":"yesterday","level":"info","target":"a","message":"bad time"}"#.to_owned(),
            r#"{"timestamp":"2026-10-15T10:00:02Z","level":"loud","target":"a","message":"bad level"}"#.to_owned(),
            r#"{"timestamp":"2026-10-15T10:00:03Z","level":"inf"#.to_owned(),
        ]);
        let result = FileLogStore.query(dir.path(), &LogQuery::recent()).unwrap();
        assert_eq!(result.records.len(), 1);
        assert_eq!(result.records[0].message, "good");
        assert_eq!(result.skipped_lines, 4);
    }

    #[test]
    fn limit_keeps_newest_and_reports_truncation() {
        let dir = tempfile::tempdir().unwrap();
        let lines: Vec<String> = (0..1_000)
            .map(|i| line("2026-10-15T10:00:00Z", "info", "a", &format!("m{i}"), None))
            .collect();
        write(dir.path(), "infamous.2026-10-15.jsonl", &lines);
        let result = FileLogStore
            .query(
                dir.path(),
                &LogQuery {
                    limit: 3,
                    ..LogQuery::recent()
                },
            )
            .unwrap();
        let messages: Vec<_> = result.records.iter().map(|r| r.message.as_str()).collect();
        assert_eq!(messages, ["m997", "m998", "m999"]);
        assert!(result.truncated);
    }

    #[test]
    fn zero_limit_returns_an_empty_result() {
        let dir = tempfile::tempdir().unwrap();
        write(
            dir.path(),
            "infamous.2026-10-15.jsonl",
            &[line("2026-10-15T10:00:00Z", "info", "a", "m", None)],
        );
        let query = LogQuery {
            limit: 0,
            ..LogQuery::recent()
        };
        let result = FileLogStore.query(dir.path(), &query).unwrap();
        assert!(result.records.is_empty());
        assert!(!result.truncated);
    }

    #[test]
    fn missing_directory_is_an_empty_result() {
        let result = FileLogStore
            .query(Path::new("/definitely/not/here"), &LogQuery::recent())
            .unwrap();
        assert!(result.records.is_empty());
        assert!(!result.truncated);
    }
}

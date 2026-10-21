//! The read-only tool layer of the diagnostics MCP server.

use std::path::PathBuf;

use infamous_application::{
    AppError, Command, Event, LogLevel, LogQuery, PluginInfo, PluginStatus,
};
use serde_json::{Value, json};

use crate::status::{StatusReading, read_status};

/// How tools reach the application: one command in, its events out.
pub type Executor<'a> = dyn FnMut(Command) -> Result<Vec<Event>, AppError> + 'a;

/// Why a tool call failed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ToolError {
    /// No tool has this name.
    #[error("unknown tool {0:?}")]
    UnknownTool(String),
    /// The arguments are wrong.
    #[error("invalid arguments: {0}")]
    InvalidArguments(String),
    /// The tool ran and failed.
    #[error("{0}")]
    Failed(String),
}

/// A tool's catalogue entry.
#[derive(Debug, Clone, PartialEq)]
pub struct ToolInfo {
    /// Tool name.
    pub name: &'static str,
    /// What it does, for the model.
    pub description: &'static str,
    /// JSON Schema of the arguments.
    pub input_schema: Value,
}

/// The tools of the diagnostics server.
#[derive(Debug, Clone)]
pub struct ToolSet {
    status_path: PathBuf,
}

fn empty_schema() -> Value {
    json!({"type": "object", "properties": {}, "additionalProperties": false})
}

fn invalid(message: impl Into<String>) -> ToolError {
    ToolError::InvalidArguments(message.into())
}

fn text(args: &serde_json::Map<String, Value>, key: &str) -> Result<Option<String>, ToolError> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => Ok(Some(s.clone())),
        Some(_) => Err(invalid(format!("{key} must be a string"))),
    }
}

fn number(args: &serde_json::Map<String, Value>, key: &str) -> Result<Option<u64>, ToolError> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v
            .as_u64()
            .map(Some)
            .ok_or_else(|| invalid(format!("{key} must be a non-negative integer"))),
    }
}

fn query_from(
    args: &serde_json::Map<String, Value>,
    now_unix_ms: i64,
) -> Result<LogQuery, ToolError> {
    let mut query = LogQuery::recent();
    if let Some(minutes) = number(args, "since_minutes")? {
        let minutes = i64::try_from(minutes).map_err(|_| invalid("since_minutes is too large"))?;
        query.since_unix_ms = Some(now_unix_ms.saturating_sub(minutes.saturating_mul(60_000)));
    }
    if let Some(level) = text(args, "level")? {
        query.min_level = Some(
            LogLevel::parse(&level).ok_or_else(|| invalid(format!("unknown level {level:?}")))?,
        );
    }
    query.target_prefix = text(args, "target")?;
    query.text = text(args, "text")?;
    query.command_id = number(args, "command_id")?;
    query.session_id = text(args, "session")?;
    if let Some(limit) = number(args, "limit")? {
        query.limit = usize::try_from(limit).map_err(|_| invalid("limit is too large"))?;
    }
    query.validate().map_err(|e| invalid(e.to_string()))?;
    Ok(query)
}

fn plugin_json(p: &PluginInfo) -> Value {
    let reason = match &p.status {
        PluginStatus::Broken { reason } => Some(reason.clone()),
        _ => None,
    };
    let mut v = json!({
        "id": p.id.0,
        "name": p.name,
        "vendor": p.vendor,
        "version": p.version,
        "origin": p.origin.code(),
        "status": p.status.code(),
    });
    if let Some(reason) = reason {
        v["reason"] = Value::String(reason);
    }
    v
}

fn run(execute: &mut Executor<'_>, command: Command) -> Result<Vec<Event>, ToolError> {
    execute(command).map_err(|e| ToolError::Failed(e.to_string()))
}

impl ToolSet {
    /// Tools reading the app status from `status_path`.
    pub fn new(status_path: PathBuf) -> Self {
        Self { status_path }
    }

    /// The catalogue.
    pub fn list(&self) -> Vec<ToolInfo> {
        vec![
            ToolInfo {
                name: "logs_query",
                description: "Read stored application log records (oldest first), optionally filtered. The newest `limit` matches are returned.",
                input_schema: json!({"type": "object", "properties": {
                    "since_minutes": {"type": "integer", "minimum": 0, "description": "only records from the last N minutes"},
                    "level": {"type": "string", "enum": ["trace", "debug", "info", "warn", "error"]},
                    "target": {"type": "string", "description": "target (module path) prefix"},
                    "text": {"type": "string", "description": "substring of the message"},
                    "command_id": {"type": "integer", "minimum": 0},
                    "session": {"type": "string", "description": "process run id"},
                    "limit": {"type": "integer", "minimum": 1, "maximum": 10000, "default": 100}
                }, "additionalProperties": false}),
            },
            ToolInfo {
                name: "logs_info",
                description: "Where the logs are written and at which level.",
                input_schema: empty_schema(),
            },
            ToolInfo {
                name: "plugins_list",
                description: "The known CLAP plugins with their status and, for broken ones, the reason.",
                input_schema: empty_schema(),
            },
            ToolInfo {
                name: "engine_health",
                description: "Audio engine health from the running app: DSP load, xruns, underruns, sample rate, buffer size. Says whether the app is running.",
                input_schema: empty_schema(),
            },
            ToolInfo {
                name: "app_status",
                description: "Whether the app is running, which project is open, unsaved changes and running background jobs.",
                input_schema: empty_schema(),
            },
        ]
    }

    /// The argument keys the tool's schema allows.
    ///
    /// The schema is the single source of truth: a key outside it is refused, so the code and
    /// the advertised `additionalProperties: false` cannot drift apart. `None` means that no
    /// tool has this name; a tool whose schema lists no property takes no argument at all.
    fn allowed_arguments(&self, name: &str) -> Option<Vec<String>> {
        let tool = self.list().into_iter().find(|tool| tool.name == name)?;
        Some(
            tool.input_schema["properties"]
                .as_object()
                .map(|properties| properties.keys().cloned().collect())
                .unwrap_or_default(),
        )
    }

    /// The arguments of a call, after refusing the ones the tool does not know.
    fn arguments_of(
        &self,
        name: &str,
        arguments: &Value,
    ) -> Result<serde_json::Map<String, Value>, ToolError> {
        let empty = serde_json::Map::new();
        let map = match arguments {
            Value::Null => &empty,
            Value::Object(map) => map,
            _ => return Err(invalid("arguments must be an object")),
        };
        let allowed = self
            .allowed_arguments(name)
            .ok_or_else(|| ToolError::UnknownTool(name.to_owned()))?;
        if let Some(unknown) = map
            .keys()
            .find(|key| !allowed.iter().any(|known| known == *key))
        {
            return Err(invalid(format!("unknown argument {unknown:?}")));
        }
        Ok(map.clone())
    }

    /// Runs one tool.
    pub fn call(
        &self,
        name: &str,
        arguments: &Value,
        now_unix_ms: i64,
        execute: &mut Executor<'_>,
    ) -> Result<Value, ToolError> {
        if self.allowed_arguments(name).is_none() {
            return Err(ToolError::UnknownTool(name.to_owned()));
        }
        let args = self.arguments_of(name, arguments)?;
        match name {
            "logs_query" => {
                let query = query_from(&args, now_unix_ms)?;
                for event in run(execute, Command::QueryLogs(query))? {
                    if let Event::LogsQueried(result) = event {
                        let records: Vec<Value> = result
                            .records
                            .iter()
                            .map(|r| {
                                json!({
                                    "timestamp_unix_ms": r.timestamp_unix_ms,
                                    "level": r.level.as_str(),
                                    "target": r.target,
                                    "message": r.message,
                                    "command_id": r.command_id,
                                    "session_id": r.session_id,
                                    "fields": r.fields,
                                })
                            })
                            .collect();
                        return Ok(json!({
                            "records": records,
                            "skipped_lines": result.skipped_lines,
                            "truncated": result.truncated,
                        }));
                    }
                }
                Err(ToolError::Failed("the log query returned no result".into()))
            }
            "logs_info" => {
                for event in run(execute, Command::GetLogSettings)? {
                    if let Event::LogSettingsReported(s) = event {
                        let modules: serde_json::Map<String, Value> = s
                            .module_levels
                            .iter()
                            .map(|(k, v)| (k.clone(), json!(v.as_str())))
                            .collect();
                        return Ok(json!({
                            "enabled": s.enabled,
                            "level": s.level.as_str(),
                            "directory": s.directory.to_string_lossy(),
                            "retention_days": s.retention_days,
                            "module_levels": modules,
                        }));
                    }
                }
                Err(ToolError::Failed("no log settings were reported".into()))
            }
            "plugins_list" => {
                for event in run(execute, Command::ListPlugins)? {
                    if let Event::PluginsListed(list) = event {
                        return Ok(Value::Array(list.iter().map(plugin_json).collect()));
                    }
                }
                Err(ToolError::Failed("no plugin list was reported".into()))
            }
            "engine_health" | "app_status" => Ok(self.snapshot(name, now_unix_ms)),
            other => Err(ToolError::UnknownTool(other.to_owned())),
        }
    }

    /// The status of the app, with the same keys whether it is running or not.
    fn snapshot(&self, tool: &str, now_unix_ms: i64) -> Value {
        let (running, reason, age_ms, status) = match read_status(&self.status_path, now_unix_ms) {
            StatusReading::Missing => (
                false,
                Some("the app has never written a status file here".to_owned()),
                None,
                None,
            ),
            StatusReading::Unreadable(why) => (
                false,
                Some(format!("the status file is unreadable: {why}")),
                None,
                None,
            ),
            StatusReading::Seen {
                status,
                age_ms,
                running,
            } => (running, None, Some(age_ms), Some(status)),
            StatusReading::Future { status, ahead_ms } => (
                false,
                Some(format!(
                    "the status file is dated in the future (by {ahead_ms} ms), so it is not believed"
                )),
                // The age of a file that cannot be placed in time is not known; it is
                // never negative.
                Some(0),
                Some(status),
            ),
        };
        if tool == "engine_health" {
            json!({
                "running": running,
                "reason": reason,
                "age_ms": age_ms,
                "engine": status.as_ref().and_then(|s| s.engine.clone()),
            })
        } else {
            json!({
                "running": running,
                "reason": reason,
                "age_ms": age_ms,
                "app_version": status.as_ref().map(|s| s.app_version.clone()),
                "pid": status.as_ref().map(|s| s.pid),
                "project": status.as_ref().and_then(|s| s.project.clone()),
                "jobs": status.as_ref().map(|s| s.jobs.clone()).unwrap_or_default(),
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::status::{AppStatus, EngineStatus, ProjectStatus, write_status};
    use infamous_application::{
        Command, Event, LogLevel, LogQueryResult, LogRecord, LogSettings, PluginInfo, PluginOrigin,
        PluginStatus,
    };
    use infamous_domain::PluginId;
    use serde_json::json;
    use std::collections::BTreeMap;
    use std::path::PathBuf;

    const NOW: i64 = 1_760_000_000_000;

    fn tools() -> (ToolSet, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        (ToolSet::new(dir.path().join("status.json")), dir)
    }

    fn record() -> LogRecord {
        LogRecord {
            timestamp_unix_ms: NOW - 1_000,
            level: LogLevel::Warn,
            target: "infamous_adapter_engine".into(),
            message: "xrun".into(),
            command_id: Some(4),
            session_id: Some("s1".into()),
            fields: BTreeMap::from([("count".to_owned(), "3".to_owned())]),
        }
    }

    /// Runs one call with an executor that records commands and answers like the real handlers.
    fn call(
        set: &ToolSet,
        name: &str,
        args: serde_json::Value,
    ) -> (Result<serde_json::Value, ToolError>, Vec<Command>) {
        let mut seen = Vec::new();
        let result = set.call(name, &args, NOW, &mut |command| {
            seen.push(command.clone());
            match command {
                Command::QueryLogs(_) => Ok(vec![Event::LogsQueried(LogQueryResult {
                    records: vec![record()],
                    skipped_lines: 2,
                    truncated: true,
                })]),
                Command::GetLogSettings => Ok(vec![Event::LogSettingsReported(
                    LogSettings::with_directory(PathBuf::from("/logs")),
                )]),
                Command::ListPlugins => Ok(vec![Event::PluginsListed(vec![PluginInfo {
                    id: PluginId("com.hai-fai.infamous.compressor".into()),
                    name: "Compressor".into(),
                    vendor: "Hai-Fai".into(),
                    version: "0.11.0".into(),
                    description: None,
                    features: vec![],
                    origin: PluginOrigin::FirstParty,
                    status: PluginStatus::Broken {
                        reason: "hash mismatch".into(),
                    },
                    update_available: None,
                }])]),
                other => panic!("a read-only tool executed {other:?}"),
            }
        });
        (result, seen)
    }

    #[test]
    fn every_listed_tool_has_a_description_and_an_object_schema() {
        let (set, _d) = tools();
        let names: Vec<_> = set.list().iter().map(|t| t.name).collect();
        assert_eq!(
            names,
            [
                "logs_query",
                "logs_info",
                "plugins_list",
                "engine_health",
                "app_status"
            ]
        );
        for tool in set.list() {
            assert!(!tool.description.is_empty());
            assert_eq!(tool.input_schema["type"], "object", "{}", tool.name);
        }
    }

    #[test]
    fn logs_query_maps_every_argument_onto_the_query() {
        let (set, _d) = tools();
        let (result, seen) = call(
            &set,
            "logs_query",
            json!({
                "since_minutes": 10, "level": "warn", "target": "infamous_adapter", "text": "xrun",
                "command_id": 4, "session": "s1", "limit": 5
            }),
        );
        let Command::QueryLogs(q) = &seen[0] else {
            panic!("{seen:?}");
        };
        assert_eq!(q.since_unix_ms, Some(NOW - 600_000));
        assert_eq!(q.min_level, Some(LogLevel::Warn));
        assert_eq!(q.target_prefix.as_deref(), Some("infamous_adapter"));
        assert_eq!(q.text.as_deref(), Some("xrun"));
        assert_eq!(q.command_id, Some(4));
        assert_eq!(q.session_id.as_deref(), Some("s1"));
        assert_eq!(q.limit, 5);
        let v = result.unwrap();
        assert_eq!(v["records"][0]["level"], "warn");
        assert_eq!(v["records"][0]["fields"]["count"], "3");
        assert_eq!(v["skipped_lines"], 2);
        assert_eq!(v["truncated"], true);
    }

    #[test]
    fn logs_query_without_arguments_uses_the_default_query() {
        let (set, _d) = tools();
        let (result, seen) = call(&set, "logs_query", json!({}));
        assert!(result.is_ok());
        assert_eq!(
            seen,
            vec![Command::QueryLogs(infamous_application::LogQuery::recent())]
        );
        assert!(
            call(&set, "logs_query", serde_json::Value::Null).0.is_ok(),
            "a missing arguments object is an empty one"
        );
    }

    #[test]
    fn bad_arguments_are_rejected_before_any_command_runs() {
        let (set, _d) = tools();
        for bad in [
            json!({"level": "loud"}),
            json!({"limit": 0}),
            json!({"limit": 99999}),
            json!({"limit": "ten"}),
            json!({"since_minutes": -1}),
            json!({"command_id": "x"}),
            json!({"text": 5}),
            json!([1, 2]),
            json!("str"),
        ] {
            let (result, seen) = call(&set, "logs_query", bad.clone());
            assert!(
                matches!(result, Err(ToolError::InvalidArguments(_))),
                "{bad}: {result:?}"
            );
            assert!(seen.is_empty(), "{bad}");
        }
    }

    #[test]
    fn an_unknown_tool_runs_nothing() {
        let (set, _d) = tools();
        for name in ["set_gain", "play", "SetPluginEnabled", "", "logs_query "] {
            let (result, seen) = call(&set, name, json!({}));
            assert_eq!(result, Err(ToolError::UnknownTool(name.into())));
            assert!(seen.is_empty());
        }
    }

    #[test]
    fn an_unknown_argument_is_rejected() {
        let (set, _d) = tools();
        for bad in [
            json!({"sinece_minutes": 10}),
            json!({"max": 3}),
            json!({"limit": 3, "x": 1}),
        ] {
            let (result, seen) = call(&set, "logs_query", bad.clone());
            assert!(
                matches!(result, Err(ToolError::InvalidArguments(_))),
                "{bad}: {result:?}"
            );
            assert!(seen.is_empty(), "{bad}");
        }
        // The tools without arguments refuse every key and every non-object.
        for tool in ["logs_info", "plugins_list", "engine_health", "app_status"] {
            for bad in [
                json!({"x": "y"}),
                json!({"limit": 3}),
                json!([1, 2]),
                json!("str"),
            ] {
                let (result, seen) = call(&set, tool, bad.clone());
                assert!(
                    matches!(result, Err(ToolError::InvalidArguments(_))),
                    "{tool}: {bad}: {result:?}"
                );
                assert!(seen.is_empty(), "{tool}: {bad}");
            }
        }
    }

    #[test]
    fn only_read_only_commands_can_ever_be_executed() {
        let (set, _d) = tools();
        for tool in set.list() {
            // Only argument sets the tool accepts are used here: an unknown argument is
            // refused before any command runs, which `an_unknown_argument_is_rejected` pins.
            for args in [json!({}), json!({"limit": 3}), serde_json::Value::Null] {
                let (_, seen) = call(&set, tool.name, args);
                for command in seen {
                    assert!(
                        matches!(
                            command,
                            Command::QueryLogs(_) | Command::GetLogSettings | Command::ListPlugins
                        ),
                        "{} executed {command:?}",
                        tool.name
                    );
                }
            }
        }
    }

    #[test]
    fn logs_info_and_plugins_list_render_their_events() {
        let (set, _d) = tools();
        let info = call(&set, "logs_info", json!({})).0.unwrap();
        assert_eq!(info["directory"], "/logs");
        assert_eq!(info["level"], "info");
        assert_eq!(info["enabled"], true);
        let plugins = call(&set, "plugins_list", json!({})).0.unwrap();
        assert_eq!(plugins[0]["id"], "com.hai-fai.infamous.compressor");
        assert_eq!(plugins[0]["origin"], "first_party");
        assert_eq!(plugins[0]["status"], "broken");
        assert_eq!(plugins[0]["reason"], "hash mismatch");
    }

    #[test]
    fn an_application_error_becomes_a_failed_tool() {
        let (set, _d) = tools();
        let result = set.call("plugins_list", &json!({}), NOW, &mut |_| {
            Err(infamous_application::AppError::Port {
                port: "PluginCatalog",
                message: "scan helper missing".into(),
            })
        });
        assert!(matches!(result, Err(ToolError::Failed(m)) if m.contains("scan helper missing")));
    }

    fn running_status(at: i64) -> AppStatus {
        AppStatus {
            written_at_unix_ms: at,
            pid: 7,
            app_version: "0.11.0".into(),
            project: Some(ProjectStatus {
                name: "Song".into(),
                stems: 2,
                dirty: false,
                path: None,
            }),
            engine: Some(EngineStatus {
                dsp_load: 0.3,
                xruns: 2,
                underruns: 0,
                read_errors: 0,
                sample_rate: 48_000,
                buffer_frames: 256,
                resampling: false,
                playing: true,
                position_frames: 480,
            }),
            jobs: vec![],
        }
    }

    #[test]
    fn engine_health_and_app_status_read_the_snapshot() {
        let (set, dir) = tools();
        write_status(&dir.path().join("status.json"), &running_status(NOW - 500)).unwrap();
        let health = call(&set, "engine_health", json!({})).0.unwrap();
        assert_eq!(health["running"], true);
        assert_eq!(health["age_ms"], 500);
        assert_eq!(health["engine"]["xruns"], 2);
        let status = call(&set, "app_status", json!({})).0.unwrap();
        assert_eq!(status["project"]["name"], "Song");
        assert_eq!(status["pid"], 7);
    }

    #[test]
    fn a_status_file_dated_in_the_future_does_not_claim_the_app_is_running() {
        let (set, dir) = tools();
        let path = dir.path().join("status.json");
        for tool in ["engine_health", "app_status"] {
            // A fresh file: the app is running.
            write_status(&path, &running_status(NOW - 500)).unwrap();
            let fresh = call(&set, tool, json!({})).0.unwrap();
            assert_eq!(fresh["running"], true, "{tool}");
            assert_eq!(fresh["age_ms"], 500, "{tool}");

            // A file dated in the future: nothing is running, and the reason says why.
            write_status(&path, &running_status(NOW + 1_000_000_000)).unwrap();
            let future = call(&set, tool, json!({})).0.unwrap();
            assert_eq!(future["running"], false, "{tool}");
            assert!(
                future["reason"]
                    .as_str()
                    .unwrap_or_default()
                    .contains("future"),
                "{tool}: {future}"
            );
            assert_eq!(future["age_ms"], 0, "{tool}");

            // The largest timestamp there is is not believed either.
            write_status(&path, &running_status(i64::MAX)).unwrap();
            let hostile = call(&set, tool, json!({})).0.unwrap();
            assert_eq!(hostile["running"], false, "{tool}");
            assert!(
                hostile["reason"]
                    .as_str()
                    .unwrap_or_default()
                    .contains("future"),
                "{tool}: {hostile}"
            );

            // An old file: the app is not running either.
            write_status(&path, &running_status(NOW - 60_000)).unwrap();
            let old = call(&set, tool, json!({})).0.unwrap();
            assert_eq!(old["running"], false, "{tool}");
        }
    }

    #[test]
    fn the_result_has_the_same_keys_whether_the_app_is_running_or_not() {
        let (set, dir) = tools();
        let path = dir.path().join("status.json");
        let keys = |value: &serde_json::Value| {
            let mut keys: Vec<String> = value
                .as_object()
                .expect("an object")
                .keys()
                .cloned()
                .collect();
            keys.sort();
            keys
        };
        for tool in ["engine_health", "app_status"] {
            let _ = std::fs::remove_file(&path);
            let missing = call(&set, tool, json!({})).0.unwrap();
            write_status(&path, &running_status(NOW - 500)).unwrap();
            let seen = call(&set, tool, json!({})).0.unwrap();
            std::fs::write(&path, b"garbage").unwrap();
            let broken = call(&set, tool, json!({})).0.unwrap();
            write_status(&path, &running_status(NOW + 1_000_000_000)).unwrap();
            let future = call(&set, tool, json!({})).0.unwrap();
            assert_eq!(keys(&missing), keys(&seen), "{tool}");
            assert_eq!(keys(&missing), keys(&broken), "{tool}");
            assert_eq!(keys(&missing), keys(&future), "{tool}");
            // The parts that are absent are null or empty, never missing.
            assert!(missing["age_ms"].is_null(), "{tool}");
            assert!(broken["age_ms"].is_null(), "{tool}");
            assert_eq!(seen["age_ms"], 500, "{tool}");
            assert_eq!(future["age_ms"], 0, "{tool}");
            assert!(missing["reason"].is_string(), "{tool}");
            assert!(broken["reason"].is_string(), "{tool}");
            assert!(future["reason"].is_string(), "{tool}");
            assert!(seen["reason"].is_null(), "{tool}");
        }
        let _ = std::fs::remove_file(&path);
        let missing = call(&set, "app_status", json!({})).0.unwrap();
        assert!(missing["app_version"].is_null());
        assert!(missing["pid"].is_null());
        assert!(missing["project"].is_null());
        assert_eq!(missing["jobs"], json!([]));
    }

    #[test]
    fn without_a_fresh_snapshot_the_app_is_reported_as_not_running_not_as_an_error() {
        let (set, dir) = tools();
        let missing = call(&set, "app_status", json!({})).0.unwrap();
        assert_eq!(missing["running"], false);
        assert!(missing["reason"].as_str().unwrap().contains("never"));
        write_status(
            &dir.path().join("status.json"),
            &running_status(NOW - 60_000),
        )
        .unwrap();
        let stale = call(&set, "engine_health", json!({})).0.unwrap();
        assert_eq!(stale["running"], false);
        assert_eq!(stale["engine"]["xruns"], 2, "the last known values remain");
        std::fs::write(dir.path().join("status.json"), b"garbage").unwrap();
        let broken = call(&set, "app_status", json!({})).0.unwrap();
        assert_eq!(broken["running"], false);
        assert!(broken["reason"].as_str().unwrap().contains("unreadable"));
    }
}

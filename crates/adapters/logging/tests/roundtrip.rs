//! Lines written by the logging layer are read back by the store.

use infamous_adapter_logging::{FileLogStore, LoggingConfig, StaticFields, build};
use infamous_application::{LogQuery, LogSettings, LogStore};

#[test]
fn written_lines_are_queryable_by_command_id() {
    let dir = tempfile::tempdir().unwrap();
    let config = LoggingConfig::new(
        LogSettings::with_directory(dir.path().to_path_buf()),
        StaticFields::new("s", "0.0.0"),
    );
    let (dispatch, runtime) = build(&config).unwrap();
    tracing::dispatcher::with_default(&dispatch, || {
        for id in [1_u64, 2] {
            let span =
                tracing::info_span!("command", command.id = id, command.kind = "GetLogSettings");
            let _entered = span.enter();
            tracing::info!(outcome = "ok", "command finished");
        }
    });
    runtime.shutdown();
    let query = LogQuery {
        command_id: Some(2),
        ..LogQuery::recent()
    };
    let result = FileLogStore.query(dir.path(), &query).unwrap();
    assert_eq!(result.records.len(), 1);
    assert_eq!(result.records[0].message, "command finished");
    assert_eq!(
        result.records[0]
            .fields
            .get("command.kind")
            .map(String::as_str),
        Some("GetLogSettings")
    );
    assert_eq!(result.skipped_lines, 0);
}

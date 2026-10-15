//! End-to-end tests of the `infamous-audio` binary.

// The helper below is not a `#[test]`, so `clippy.toml` does not exempt its `unwrap`.
#![allow(clippy::unwrap_used)]

use std::path::Path;
use std::process::{Command, Output};

fn infamous_audio(log_dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_infamous-audio"))
        .arg("--log-dir")
        .arg(log_dir)
        .args(args)
        .output()
        .unwrap()
}

#[test]
fn a_command_is_logged_and_queryable_by_the_next_run() {
    let dir = tempfile::tempdir().unwrap();
    let first = infamous_audio(dir.path(), &["logs", "query", "--json"]);
    assert!(
        first.status.success(),
        "{}",
        String::from_utf8_lossy(&first.stderr)
    );
    let second = infamous_audio(dir.path(), &["logs", "query", "--json"]);
    assert!(
        second.status.success(),
        "{}",
        String::from_utf8_lossy(&second.stderr)
    );
    let lines: Vec<serde_json::Value> = String::from_utf8(second.stdout)
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    let finished = lines
        .iter()
        .find(|l| l["message"] == "command finished")
        .expect("first run's command is in the log");
    assert_eq!(finished["fields"]["command.kind"], "QueryLogs");
    assert_eq!(finished["command_id"], 1);
}

fn json_lines(output: Output) -> Vec<serde_json::Value> {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout)
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}

#[test]
fn command_id_with_session_selects_one_run() {
    let dir = tempfile::tempdir().unwrap();
    // Two earlier runs, each with command id 1 for its own query.
    infamous_audio(dir.path(), &["logs", "query", "--json"]);
    infamous_audio(dir.path(), &["logs", "query", "--json"]);

    let by_id = json_lines(infamous_audio(
        dir.path(),
        &["logs", "query", "--json", "--command-id", "1"],
    ));
    let sessions: std::collections::BTreeSet<&str> = by_id
        .iter()
        .filter_map(|l| l["session_id"].as_str())
        .collect();
    assert!(sessions.len() >= 2, "command id 1 spans runs: {sessions:?}");

    // Results are oldest first, so the first record belongs to the first run.
    let first_run = by_id[0]["session_id"].as_str().unwrap().to_owned();
    let one_run = json_lines(infamous_audio(
        dir.path(),
        &[
            "logs",
            "query",
            "--json",
            "--command-id",
            "1",
            "--session",
            &first_run,
        ],
    ));
    assert!(!one_run.is_empty());
    assert!(
        one_run
            .iter()
            .all(|l| l["session_id"] == first_run.as_str())
    );
    assert!(
        one_run
            .iter()
            .any(|l| l["message"] == "command finished" && l["command_id"] == 1),
        "{one_run:?}"
    );
}

#[test]
fn settings_shows_the_effective_directory() {
    let dir = tempfile::tempdir().unwrap();
    let out = infamous_audio(dir.path(), &["logs", "settings"]);
    assert!(out.status.success());
    let text = String::from_utf8(out.stdout).unwrap();
    assert!(text.contains(&dir.path().display().to_string()), "{text}");
    assert!(text.contains("level: info"), "{text}");
    assert!(text.contains("status: writing to"), "{text}");
}

#[test]
fn unwritable_log_dir_reports_degraded_status() {
    let dir = tempfile::tempdir().unwrap();
    // A regular file where the log directory should be: the files cannot be created.
    let blocker = dir.path().join("blocker");
    std::fs::write(&blocker, b"x").unwrap();
    let out = infamous_audio(&blocker, &["logs", "settings"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("cannot write log files"),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        String::from_utf8_lossy(&out.stdout).contains("status: degraded"),
        "{}",
        String::from_utf8_lossy(&out.stdout)
    );
}

#[test]
fn invalid_query_fails_with_a_message() {
    let dir = tempfile::tempdir().unwrap();
    let out = infamous_audio(dir.path(), &["logs", "query", "--limit", "0"]);
    assert_eq!(out.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("invalid log query"), "{stderr}");
    assert_eq!(
        stderr.matches("limit must be between 1 and 10000").count(),
        1,
        "{stderr}"
    );
}

#[test]
fn relative_log_dir_is_rejected() {
    let out = Command::new(env!("CARGO_BIN_EXE_infamous-audio"))
        .args(["--log-dir", "relative/logs", "logs", "settings"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stderr).contains("absolute"));
}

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

#[test]
fn settings_shows_the_effective_directory() {
    let dir = tempfile::tempdir().unwrap();
    let out = infamous_audio(dir.path(), &["logs", "settings"]);
    assert!(out.status.success());
    let text = String::from_utf8(out.stdout).unwrap();
    assert!(text.contains(&dir.path().display().to_string()), "{text}");
    assert!(text.contains("level: info"), "{text}");
}

#[test]
fn invalid_query_fails_with_a_message() {
    let dir = tempfile::tempdir().unwrap();
    let out = infamous_audio(dir.path(), &["logs", "query", "--limit", "0"]);
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stderr).contains("invalid log query"));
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

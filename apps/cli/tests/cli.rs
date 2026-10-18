//! End-to-end tests of the `infamous-audio` binary.

// The helper below is not a `#[test]`, so `clippy.toml` does not exempt its `unwrap`.
#![allow(clippy::unwrap_used)]

use std::path::Path;
use std::process::{Command, Output};

fn run_cli(log_dir: &Path, args: &[&str]) -> Output {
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
    let first = run_cli(dir.path(), &["logs", "query", "--json"]);
    assert!(
        first.status.success(),
        "{}",
        String::from_utf8_lossy(&first.stderr)
    );
    let second = run_cli(dir.path(), &["logs", "query", "--json"]);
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
    run_cli(dir.path(), &["logs", "query", "--json"]);
    run_cli(dir.path(), &["logs", "query", "--json"]);

    let by_id = json_lines(run_cli(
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
    let one_run = json_lines(run_cli(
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
    let out = run_cli(dir.path(), &["logs", "settings"]);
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
    let out = run_cli(&blocker, &["logs", "settings"]);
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
    let out = run_cli(dir.path(), &["logs", "query", "--limit", "0"]);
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

/// A command that does not manage plugins must leave the crash ledger alone: opening the
/// mutable catalog recovers from a "crash" and rewrites the state file, which would wipe
/// the running application's crash-detection data and silently disarm the confirmation
/// gate for third-party plugins (review finding M5).
#[test]
fn log_commands_leave_the_plugin_crash_ledger_untouched() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    let config = dir.path().join("config");
    std::fs::create_dir_all(&home).unwrap();
    std::fs::create_dir_all(&config).unwrap();
    // The app is running: a third-party plugin is active right now, recorded in the ledger.
    let state_file = config.join("infamous-audio/plugins-state.json");
    std::fs::create_dir_all(state_file.parent().unwrap()).unwrap();
    let ledger = br#"{"active": ["com.example.running"], "enabled": ["com.example.running"]}"#;
    std::fs::write(&state_file, ledger).unwrap();

    let out = Command::new(env!("CARGO_BIN_EXE_infamous-audio"))
        .arg("--log-dir")
        .arg(dir.path().join("logs"))
        .args(["logs", "settings"])
        .env("HOME", &home)
        .env("XDG_CONFIG_HOME", &config)
        .env("XDG_DATA_HOME", dir.path().join("data"))
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    // Reading the logs must not touch the ledger: the active plugin is neither moved to
    // the crash suspects nor cleared, so the running app's crash detection keeps working.
    assert_eq!(
        std::fs::read(&state_file).unwrap(),
        ledger,
        "the plugin crash ledger was rewritten by a log command"
    );
}

/// The plugin subcommands split into two kinds: only the ones that *manage* the catalog
/// open it mutably and recover the crash ledger, so a plugin active at the last unclean
/// exit becomes a crash suspect again (review finding M5: this must not be weakened).
/// `list` and `scan` — precisely the commands someone runs beside the running
/// application — open it read-only, so they can neither wipe that application's `active`
/// list nor disarm the D6 crash-confirmation gate (final review Fix 2).
/// The managing subcommands keep the full semantics for an entry nobody can vouch for: this
/// ledger names no owner (a file written before owners existed), so opening the catalog recovers
/// it. An entry whose owner is alive is *not* recovered — see
/// `a_plugin_command_leaves_a_running_apps_ledger_entry_alone`.
#[test]
fn only_mutating_plugin_commands_recover_the_crash_ledger() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    let config = dir.path().join("config");
    std::fs::create_dir_all(&home).unwrap();
    let state_file = config.join("infamous-audio/plugins-state.json");
    std::fs::create_dir_all(state_file.parent().unwrap()).unwrap();
    let ledger = br#"{"active": ["com.example.running"], "enabled": ["com.example.running"]}"#;
    let run = |args: &[&str]| {
        // Each phase starts from the same ledger, so one run's writes cannot mask another's.
        std::fs::write(&state_file, ledger).unwrap();
        Command::new(env!("CARGO_BIN_EXE_infamous-audio"))
            .arg("--log-dir")
            .arg(dir.path().join("logs"))
            .arg("--scan-helper")
            .arg(env!("CARGO_BIN_EXE_infamous-audio"))
            .args(args)
            .env("HOME", &home)
            .env("XDG_CONFIG_HOME", &config)
            .env("XDG_DATA_HOME", dir.path().join("data"))
            .output()
            .unwrap()
    };

    // `list` leaves the ledger byte-for-byte as it was: the running app's active list and
    // its crash detection keep working.
    let out = run(&["plugin", "list"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(
        std::fs::read(&state_file).unwrap(),
        ledger,
        "`plugin list` rewrote the crash ledger"
    );

    // `scan` only rescans the folders; the ledger must come through untouched as well.
    let out = run(&["plugin", "scan"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(
        std::fs::read(&state_file).unwrap(),
        ledger,
        "`plugin scan` rewrote the crash ledger"
    );

    // The managing subcommands keep the full semantics: opening the catalog recovers the
    // ledger. `enable` reports an unknown plugin here (the test installs none), but the
    // recovery happens when the mutable catalog opens, before the command body runs.
    let out = run(&["plugin", "enable", "com.example.running"]);
    assert_eq!(out.status.code(), Some(1));
    let state: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&state_file).unwrap()).unwrap();
    assert_eq!(state["active"], serde_json::json!([]), "{state}");
    assert_eq!(
        state["suspects"],
        serde_json::json!(["com.example.running"]),
        "{state}"
    );
}

/// Review finding I2 end to end: `plugin enable` run while the desktop app is open (it holds a
/// lease and has a third-party plugin loaded) must leave the app's ledger entry alone; the
/// same entry with a dead owner is a crash and is recovered.
#[test]
fn a_plugin_command_leaves_a_running_apps_ledger_entry_alone() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    let config = dir.path().join("config");
    std::fs::create_dir_all(&home).unwrap();
    let state_file = config.join("infamous-audio/plugins-state.json");
    let leases = state_file.with_extension("leases");
    std::fs::create_dir_all(&leases).unwrap();
    let ledger = br#"{"active": ["com.example.running"], "enabled": ["com.example.running"],
        "owners": {"com.example.running": ["app-1"]}}"#;
    let run = |args: &[&str]| {
        std::fs::write(&state_file, ledger).unwrap();
        Command::new(env!("CARGO_BIN_EXE_infamous-audio"))
            .arg("--log-dir")
            .arg(dir.path().join("logs"))
            .args(args)
            .env("HOME", &home)
            .env("XDG_CONFIG_HOME", &config)
            .env("XDG_DATA_HOME", dir.path().join("data"))
            .output()
            .unwrap()
    };
    let read_state = || -> serde_json::Value {
        serde_json::from_slice(&std::fs::read(&state_file).unwrap()).unwrap()
    };

    // The app is alive: its lease file exists and is locked by this test process.
    let app = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .open(leases.join("app-1"))
        .unwrap();
    app.lock().unwrap();
    let out = run(&["plugin", "enable", "com.example.running"]);
    assert_eq!(out.status.code(), Some(1), "an unknown plugin is reported");
    let state = read_state();
    assert_eq!(
        state["active"],
        serde_json::json!(["com.example.running"]),
        "{state}"
    );
    assert_eq!(
        state["owners"]["com.example.running"],
        serde_json::json!(["app-1"]),
        "{state}"
    );
    assert_eq!(state["suspects"], serde_json::json!([]), "{state}");
    assert_eq!(
        state["enabled"],
        serde_json::json!(["com.example.running"]),
        "{state}"
    );

    // The app died: the lock is gone with it, the file stays. Now it is a crash.
    drop(app);
    let out = run(&["plugin", "enable", "com.example.running"]);
    assert_eq!(out.status.code(), Some(1));
    let state = read_state();
    assert_eq!(state["active"], serde_json::json!([]), "{state}");
    assert_eq!(
        state["suspects"],
        serde_json::json!(["com.example.running"]),
        "{state}"
    );
}

/// `logs` has nothing to do with the plugin folders: a missing `HOME` (a service, a container)
/// must not stop it as long as the log directory is given.
#[test]
fn logs_do_not_need_a_home_directory() {
    let dir = tempfile::tempdir().unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_infamous-audio"))
        .arg("--log-dir")
        .arg(dir.path())
        .args(["logs", "settings"])
        .env_remove("HOME")
        .env_remove("XDG_STATE_HOME")
        .env_remove("XDG_CONFIG_HOME")
        .env_remove("XDG_DATA_HOME")
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

/// The plugin commands do need a home (that is where installed plugins and the ledger live)
/// and say so instead of guessing.
#[test]
fn plugin_commands_say_why_they_need_a_home_directory() {
    let dir = tempfile::tempdir().unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_infamous-audio"))
        .arg("--log-dir")
        .arg(dir.path())
        .args(["plugin", "list"])
        .env_remove("HOME")
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("HOME is not set"),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

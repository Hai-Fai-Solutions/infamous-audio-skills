# Task 12 — M8 (confirm): `plugin enable` on a crash suspect needs `--yes`

> Task 12 of the plugin SDK follow-ups plan. Read [`shared-constraints.md`](shared-constraints.md) first.
>
> **Depends on:** Task 11 (the `layout`/`ensure_helper` code in `run`) · **Can run in parallel with:** 1–9, 13–23 (not with 10, 11: same file) · **Shared files (append conflicts possible):** `apps/cli/src/main.rs`, `apps/cli/tests/cli.rs`
> **Gates sub-project 4:** no

**The gap (review M8, last clause).** A third-party plugin that was loaded when the app crashed is a *crash
suspect* (`PluginStatus::NeedsConfirmation`); the catalog's contract is that `set_enabled(id, true)` on it *is*
the confirmation ("Enabling a crash suspect confirms it"). The CLI's `plugin enable <id>` performs that
confirmation without ever asking: one typo-free command and the plugin that probably took the app down is
loaded again on the next start.

**The fix.** `plugin enable <id>` looks the plugin up first. If it needs confirmation and `--yes` was not
given, the command stops (exit code 1) with an explanation and changes nothing. With `--yes` it enables as
before. No interactive prompt: the CLI is used from scripts and from a shell, and a flag works in both
(the README lists "prompt on a terminal" as an optional follow-up). `disable` and every other status are
unaffected.

The end-to-end test uses the global option `--scan-helper <path>` that Task 11 added, pointing it at a shell
script that prints a scan report.

**Files:**
- Modify: `apps/cli/src/main.rs` (`PluginCommand::Enable { id, yes }`, `plugins`, `refuse_unconfirmed_suspect`, unit test)
- Test: `apps/cli/tests/cli.rs` (unix only)

**Interfaces:**
- Consumes: `Command::ListPlugins`, `Event::PluginsListed(Vec<PluginInfo>)`, `PluginStatus::NeedsConfirmation`, `PluginLayout` (Task 11).
- Produces: `infamous-audio plugin enable <id> [--yes]`.

- [ ] **Step 1: Write the failing tests**

`apps/cli/src/main.rs` `mod tests` — the parse test (and adjust the existing `plugin_command` expectations:
`Command::SetPluginEnabled` is unchanged, so only the new flag needs a test):

```rust
    #[test]
    fn enable_takes_an_optional_yes_flag() {
        let parse = |args: &[&str]| {
            let line = ["infamous-audio", "plugin"].into_iter().chain(args.iter().copied());
            match Cli::try_parse_from(line).expect("the command line parses").command {
                TopLevel::Plugin(command) => command,
                TopLevel::Logs(_) => panic!("expected the plugin subcommand"),
            }
        };
        assert!(matches!(parse(&["enable", "a"]), PluginCommand::Enable { yes: false, .. }));
        assert!(matches!(parse(&["enable", "a", "--yes"]), PluginCommand::Enable { yes: true, .. }));
    }
```

`apps/cli/tests/cli.rs` (add `use std::path::PathBuf;` next to `Path`):

```rust
/// A "scan helper" that reports one third-party plugin, whatever bundle it is given.
#[cfg(unix)]
fn fake_helper(dir: &Path) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let path = dir.join("fake-scan");
    std::fs::write(
        &path,
        "#!/bin/sh\necho '{\"schema\":1,\"plugins\":[{\"id\":\"com.example.tp\",\"name\":\"Third\",\
         \"vendor\":\"\",\"version\":\"1.0\",\"description\":null,\"features\":[]}]}'\n",
    )
    .unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    path
}

/// Review finding M8: `plugin enable` on a crash suspect is the confirmation the catalog asks
/// for, so it must be given on purpose.
#[cfg(unix)]
#[test]
fn enabling_a_crash_suspect_needs_confirmation() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    std::fs::create_dir_all(home.join(".clap")).unwrap();
    std::fs::write(home.join(".clap/tp.clap"), b"x").unwrap();
    let config = dir.path().join("config");
    let state_file = config.join("infamous-audio/plugins-state.json");
    std::fs::create_dir_all(state_file.parent().unwrap()).unwrap();
    let helper = fake_helper(dir.path());
    let suspect_ledger = br#"{"suspects": ["com.example.tp"]}"#;
    let run = |args: &[&str]| {
        std::fs::write(&state_file, suspect_ledger).unwrap();
        Command::new(env!("CARGO_BIN_EXE_infamous-audio"))
            .arg("--log-dir")
            .arg(dir.path().join("logs"))
            .arg("--scan-helper")
            .arg(&helper)
            .arg("--bundled-plugins")
            .arg(dir.path().join("bundled"))
            .arg("--allow-third-party")
            .args(args)
            .env("HOME", &home)
            .env("XDG_CONFIG_HOME", &config)
            .env("XDG_DATA_HOME", dir.path().join("data"))
            .output()
            .unwrap()
    };
    let ledger = || -> serde_json::Value {
        serde_json::from_slice(&std::fs::read(&state_file).unwrap()).unwrap()
    };

    // `list` shows it as a suspect (the fixture is wired correctly).
    let listed = run(&["plugin", "list"]);
    assert!(
        String::from_utf8_lossy(&listed.stdout).contains("needs-confirmation"),
        "{}",
        String::from_utf8_lossy(&listed.stdout)
    );

    // Without --yes: refused, explained, nothing changed.
    let refused = run(&["plugin", "enable", "com.example.tp"]);
    assert_eq!(refused.status.code(), Some(1));
    let message = String::from_utf8_lossy(&refused.stderr);
    assert!(message.contains("--yes"), "{message}");
    assert!(message.contains("crash"), "{message}");
    assert_eq!(ledger()["suspects"], serde_json::json!(["com.example.tp"]));
    assert_eq!(ledger()["enabled"], serde_json::json!([]));

    // With --yes: confirmed.
    let confirmed = run(&["plugin", "enable", "com.example.tp", "--yes"]);
    assert!(
        confirmed.status.success(),
        "{}",
        String::from_utf8_lossy(&confirmed.stderr)
    );
    assert_eq!(ledger()["suspects"], serde_json::json!([]));
    assert_eq!(ledger()["enabled"], serde_json::json!(["com.example.tp"]));
}

/// Guard: an ordinary disabled third-party plugin enables without ceremony.
#[cfg(unix)]
#[test]
fn enabling_an_ordinary_plugin_needs_no_confirmation() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    std::fs::create_dir_all(home.join(".clap")).unwrap();
    std::fs::write(home.join(".clap/tp.clap"), b"x").unwrap();
    let helper = fake_helper(dir.path());
    let out = Command::new(env!("CARGO_BIN_EXE_infamous-audio"))
        .arg("--log-dir")
        .arg(dir.path().join("logs"))
        .arg("--scan-helper")
        .arg(&helper)
        .arg("--bundled-plugins")
        .arg(dir.path().join("bundled"))
        .arg("--allow-third-party")
        .args(["plugin", "enable", "com.example.tp"])
        .env("HOME", &home)
        .env("XDG_CONFIG_HOME", dir.path().join("config"))
        .env("XDG_DATA_HOME", dir.path().join("data"))
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
}
```

- [ ] **Step 2: Run to verify they fail**

Run: `cargo test -p infamous-cli`
Expected: FAIL — the unit-test target does not compile (`E0026`: `yes` is not a field of
`PluginCommand::Enable`). Because that compile error stops the whole `cargo test -p infamous-cli` run, the
end-to-end test is not reached that way: run `cargo test -p infamous-cli --test cli enabl` to see it fail
at `refused.status.code()` (`Some(0)`: the suspect was enabled without asking). If
`enabling_an_ordinary_plugin_needs_no_confirmation` fails, the fixture (`fake_helper`, `--scan-helper`) is
wrong, not the feature.

- [ ] **Step 3: Implement**

`PluginCommand::Enable`:
```rust
    /// Enable an installed plugin.
    Enable {
        /// CLAP id of the plugin.
        id: String,
        /// Confirm a plugin that was loaded when the application last crashed.
        #[arg(long)]
        yes: bool,
    },
```
`to_command`: `Self::Enable { id, .. } => Command::SetPluginEnabled { id: PluginId(id.clone()), enabled: true }`.
`plugins`:

```rust
fn plugins(app: &mut Application, command: PluginCommand) -> anyhow::Result<()> {
    if let PluginCommand::Enable { id, yes: false } = &command {
        refuse_unconfirmed_suspect(app, id)?;
    }
    // … the existing loop over `app.execute(command.to_command())?` …
```
and

```rust
/// Enabling a crash suspect is the confirmation that it may load again (the catalog's contract),
/// so it must be asked for explicitly with `--yes`.
fn refuse_unconfirmed_suspect(app: &mut Application, id: &str) -> anyhow::Result<()> {
    for event in app.execute(Command::ListPlugins)? {
        if let Event::PluginsListed(list) = event
            && let Some(plugin) = list.iter().find(|plugin| plugin.id.0 == id)
            && plugin.status == PluginStatus::NeedsConfirmation
        {
            bail!(
                "{id} was loaded when the application last crashed. Enabling it loads it again. \
                 If you are sure, run `infamous-audio plugin enable {id} --yes`."
            );
        }
    }
    Ok(())
}
```

- [ ] **Step 4: Run to verify they pass**

Run: `cargo test -p infamous-cli`
Expected: PASS.

- [ ] **Step 5: Gate and commit**

```bash
mise run rs-check
git add apps/cli
git commit -m "fix(cli): require --yes to enable a plugin that was active during a crash"
```

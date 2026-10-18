# Task 11 — M8 (helper and bundled folder): the CLI finds its scan helper and the first-party bundles

> Task 11 of the plugin SDK follow-ups plan. Read [`shared-constraints.md`](shared-constraints.md) first.
>
> **Depends on:** Task 10 (same function in `apps/cli/src/main.rs`) · **Can run in parallel with:** 1–9 · **Shared files (append conflicts possible):** `apps/cli/src/main.rs` (Tasks 10, 12), `xtask/src/{main,package}.rs` (Task 20 edits `xtask/src/arch.rs` and `main.rs`' `run_arch_check` only)
> **Gates sub-project 4:** no (advised before app-shell Task 25, the desktop bootstrap that uses the same `exe_dir/plugins` + `exe_dir/infamous-plugin-scan` contract)

**The gap (review M8 and P6: "the CLI integration story is not planned end to end").**

1. The CLI starts `exe_dir/infamous-plugin-scan` — but that binary belongs to the *engine* crate and is only a
   dev-dependency of the CLI, so `cargo build -p infamous-cli` never produces it. Every bundle then scans as
   `broken: cannot start …/infamous-plugin-scan`.
2. The CLI reads first-party bundles from `exe_dir/plugins`, but `cargo xtask package-plugins` writes
   `infamous-compressor.clap` and `manifest.json` into the folder cargo built into (`target/release`), not
   into a `plugins` subfolder. `mise.toml`'s `plugin-validate` and the `real_helper` tests rely on that, so it
   stays.

**The decision (contract for CLI and, in app-shell Task 25, the desktop app).**

| What | Where |
|---|---|
| scan helper | `<exe_dir>/infamous-plugin-scan` |
| first-party bundles + manifest | `<exe_dir>/plugins/` (the shipped layout); if that folder does not exist and `<exe_dir>/manifest.json` does, `<exe_dir>` itself (the cargo layout `package-plugins` produces); `--bundled-plugins <dir>` overrides both; `--scan-helper <path>` (new) overrides the helper |
| producing both for development | new `cargo xtask dist [--profile <name>]`: `package-plugins` (shippable set, no test fixture) **plus** a `cargo build` of `infamous-plugin-scan` and `infamous-audio` into the same profile folder |
| a missing helper | `plugin …` commands stop with a message naming the path and the command that builds it, instead of listing every plugin as broken |

**Files:**
- Modify: `apps/cli/src/main.rs` (`Cli.scan_helper`, `PluginLayout`, `resolve_layout`, `ensure_helper`, `run`, `catalog_config`, tests)
- Modify: `apps/cli/tests/cli.rs` (every test that runs a `plugin` command passes `--scan-helper`)
- Modify: `xtask/src/package.rs` (`tool_build_args`, `build_tools`, test), `xtask/src/main.rs` (`dist` command, usage text)

**Interfaces:**
- Consumes: `infamous_adapter_plugins::MANIFEST_FILE`, `package::package_plugins`.
- Produces: global option `--scan-helper <path>`; `struct PluginLayout { bundled_dir: PathBuf, helper: PathBuf }`; `fn resolve_layout(exe_dir: &Path, bundled_override: Option<&Path>) -> PluginLayout`; `fn ensure_helper(layout: &PluginLayout) -> anyhow::Result<()>` (all private to the CLI); `xtask::package::{tool_build_args(profile: &str) -> Vec<String>, build_tools(profile: &str) -> Result<(), String>}`; the `dist` subcommand.

- [ ] **Step 1: Inventory — prove the build command**

`api-inventory.md` V7 (Task 0) must read: `cargo build --profile dev -p infamous-adapter-engine -p infamous-cli
--bin infamous-plugin-scan --bin infamous-audio` produces both binaries in `target/debug/`. If cargo rejects
the combination of `-p` and `--bin` (it errors when a named bin exists in none of the selected packages — it
should not here, each name exists in one), split `tool_build_args` into two invocations and say so in the
ledger. Run it now:

```bash
cargo build --quiet --profile dev -p infamous-adapter-engine -p infamous-cli --bin infamous-plugin-scan --bin infamous-audio
ls target/debug/infamous-plugin-scan target/debug/infamous-audio
```

- [ ] **Step 2: Write the failing tests**

`apps/cli/src/main.rs`, in `mod tests`:

```rust
    #[test]
    fn the_shipped_layout_keeps_the_bundles_in_a_plugins_folder() {
        let exe_dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(exe_dir.path().join("plugins")).unwrap();
        let layout = resolve_layout(exe_dir.path(), None);
        assert_eq!(layout.bundled_dir, exe_dir.path().join("plugins"));
        assert_eq!(layout.helper, exe_dir.path().join(helper_file_name()));
    }

    /// `cargo xtask dist` leaves bundles and `manifest.json` next to the binaries.
    #[test]
    fn the_cargo_layout_uses_the_executable_folder_when_it_holds_a_manifest() {
        let exe_dir = tempfile::tempdir().unwrap();
        std::fs::write(exe_dir.path().join(MANIFEST_FILE), b"{}").unwrap();
        let layout = resolve_layout(exe_dir.path(), None);
        assert_eq!(layout.bundled_dir, exe_dir.path());
    }

    #[test]
    fn a_plugins_folder_wins_over_a_manifest_next_to_the_binary() {
        let exe_dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(exe_dir.path().join("plugins")).unwrap();
        std::fs::write(exe_dir.path().join(MANIFEST_FILE), b"{}").unwrap();
        assert_eq!(
            resolve_layout(exe_dir.path(), None).bundled_dir,
            exe_dir.path().join("plugins")
        );
    }

    #[test]
    fn an_explicit_folder_beats_every_guess() {
        let exe_dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(exe_dir.path().join("plugins")).unwrap();
        let layout = resolve_layout(exe_dir.path(), Some(Path::new("/opt/plugins")));
        assert_eq!(layout.bundled_dir, PathBuf::from("/opt/plugins"));
    }

    #[test]
    fn nothing_found_defaults_to_the_plugins_folder_and_lists_nothing() {
        let exe_dir = tempfile::tempdir().unwrap();
        assert_eq!(
            resolve_layout(exe_dir.path(), None).bundled_dir,
            exe_dir.path().join("plugins")
        );
    }

    /// Review finding M8: without the helper every plugin used to show up as broken.
    #[test]
    fn a_missing_helper_is_explained_with_the_command_that_builds_it() {
        let exe_dir = tempfile::tempdir().unwrap();
        let layout = resolve_layout(exe_dir.path(), None);
        let error = ensure_helper(&layout).unwrap_err().to_string();
        assert!(error.contains(&helper_file_name()), "{error}");
        assert!(error.contains("cargo xtask dist"), "{error}");

        std::fs::write(&layout.helper, b"").unwrap();
        assert!(ensure_helper(&layout).is_ok());
    }
```

(`use infamous_adapter_plugins::MANIFEST_FILE;` goes into the file's imports; `tempfile` is already a
dev-dependency of the CLI.)

`xtask/src/package.rs`, in `mod tests`:

```rust
    /// The helper and the CLI are built into the same profile folder as the bundles, so the CLI
    /// finds `infamous-plugin-scan` next to itself (review finding M8).
    #[test]
    fn dist_builds_the_scan_helper_and_the_cli_in_the_requested_profile() {
        let args = tool_build_args("release");
        assert_eq!(args[0], "build");
        let joined = args.join(" ");
        assert!(joined.contains("--profile release"), "{joined}");
        assert!(joined.contains("-p infamous-adapter-engine"), "{joined}");
        assert!(joined.contains("-p infamous-cli"), "{joined}");
        assert!(joined.contains("--bin infamous-plugin-scan"), "{joined}");
        assert!(joined.contains("--bin infamous-audio"), "{joined}");
    }
```

- [ ] **Step 3: Run to verify they fail**

Run: `cargo test -p infamous-cli --bin infamous-audio layout && cargo test -p xtask dist_builds`
Expected: FAIL to compile — `cannot find function resolve_layout`, `ensure_helper`, `helper_file_name`,
`tool_build_args`.

- [ ] **Step 4: Implement**

`apps/cli/src/main.rs` — add `MANIFEST_FILE` to the `infamous_adapter_plugins` import, then:

```rust
/// Where the CLI finds the first-party bundles and the scan helper (review finding M8).
///
/// The contract, shared with the desktop app: the helper is `<exe_dir>/infamous-plugin-scan`;
/// the bundles are in `<exe_dir>/plugins/`, or — the layout `cargo xtask dist` leaves in
/// `target/<profile>/` — in `<exe_dir>` itself when that holds a `manifest.json`. An explicit
/// `--bundled-plugins` folder beats both.
struct PluginLayout {
    bundled_dir: PathBuf,
    helper: PathBuf,
}

/// The file name of the scan helper on this platform.
fn helper_file_name() -> String {
    format!("infamous-plugin-scan{}", std::env::consts::EXE_SUFFIX)
}

fn resolve_layout(exe_dir: &Path, bundled_override: Option<&Path>) -> PluginLayout {
    let shipped = exe_dir.join("plugins");
    let bundled_dir = match bundled_override {
        Some(dir) => dir.to_path_buf(),
        None if shipped.is_dir() => shipped,
        None if exe_dir.join(MANIFEST_FILE).is_file() => exe_dir.to_path_buf(),
        None => shipped,
    };
    PluginLayout {
        bundled_dir,
        helper: exe_dir.join(helper_file_name()),
    }
}

/// The plugin commands scan bundles through the helper process; without it every bundle would
/// be listed as broken, which hides the actual problem.
fn ensure_helper(layout: &PluginLayout) -> anyhow::Result<()> {
    if layout.helper.is_file() {
        return Ok(());
    }
    bail!(
        "the plugin scan helper is missing: {} does not exist. Build it next to the CLI with \
         `cargo xtask dist` (or `cargo build -p infamous-adapter-engine --bin infamous-plugin-scan`).",
        layout.helper.display()
    )
}
```

In `run` (make the parameter `mut cli: Cli`): after `exe_dir`, compute the layout, let `--scan-helper`
override the helper, build the catalog configuration (which reports a missing `HOME` first), and only then
check the helper for the `plugin` commands:

```rust
    let mut layout = resolve_layout(&exe_dir, cli.bundled_plugins.as_deref());
    if let Some(helper) = cli.scan_helper.take() {
        layout.helper = helper;
    }
    let catalog_config =
        catalog_config(&cli.command, layout.bundled_dir.clone(), cli.allow_third_party)?;
    if matches!(cli.command, TopLevel::Plugin(_)) {
        ensure_helper(&layout)?;
    }
    let scanner = Box::new(ProcessScanner::new(layout.helper.clone()));
```

`Cli` gains

```rust
    /// The scan helper to run (default: `infamous-plugin-scan` next to this executable).
    #[arg(long, global = true)]
    scan_helper: Option<PathBuf>,
```

and `catalog_config`'s signature becomes `(command: &TopLevel, bundled_dir: PathBuf, allow_third_party: bool)`
(delete its `bundled`/`exe_dir` parameters and the `bundled.map_or_else(…)` line).

**Existing CLI tests must not depend on a helper binary being built.** A test that runs a `plugin` command
now needs an existing file as helper; it is never executed when the test has no bundles. In
`apps/cli/tests/cli.rs` add `.arg("--scan-helper").arg(env!("CARGO_BIN_EXE_infamous-audio"))` to the
command of every test that runs a `plugin` subcommand — find them with `grep -n '"plugin"' apps/cli/tests/cli.rs`
(at least `only_mutating_plugin_commands_recover_the_crash_ledger` and, if Task 3 has landed,
`a_plugin_command_leaves_a_running_apps_ledger_entry_alone`). Without this the tests pass only when some earlier
build happened to leave `infamous-plugin-scan` in `target/debug/`.

`xtask/src/package.rs`:

```rust
/// The cargo invocation that builds the scan helper and the CLI into the profile's own folder,
/// next to the bundles `package_plugins` writes there (the CLI's "cargo layout").
pub fn tool_build_args(profile: &str) -> Vec<String> {
    [
        "build",
        "--quiet",
        "--profile",
        profile,
        "-p",
        "infamous-adapter-engine",
        "-p",
        "infamous-cli",
        "--bin",
        "infamous-plugin-scan",
        "--bin",
        "infamous-audio",
    ]
    .iter()
    .map(|arg| (*arg).to_owned())
    .collect()
}

/// Builds the scan helper and the CLI (see [`tool_build_args`]).
pub fn build_tools(profile: &str) -> Result<(), String> {
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".to_owned());
    let output = Command::new(cargo)
        .args(tool_build_args(profile))
        .output()
        .map_err(|error| format!("cannot run cargo build: {error}"))?;
    if output.status.success() {
        Ok(())
    } else {
        Err(format!(
            "building the scan helper and the CLI failed:\n{}",
            String::from_utf8_lossy(&output.stderr)
        ))
    }
}
```

`xtask/src/main.rs`: add `Some("dist") => run_dist(),` to the match, a usage line
`cargo xtask dist [--profile <name>]`, and

```rust
/// `cargo xtask dist [--profile <name>]`: the shippable plugins plus the scan helper and the CLI,
/// all in `target/<profile>/`, so `target/<profile>/infamous-audio plugin list` works.
fn run_dist() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(2).collect();
    let profile = match args.as_slice() {
        [] => "release".to_owned(),
        [flag, value] if flag == "--profile" => value.clone(),
        _ => {
            eprintln!("usage: cargo xtask dist [--profile <name>]");
            return ExitCode::from(2);
        }
    };
    let result = package::package_plugins(&profile, None, false)
        .and_then(|bundles| package::build_tools(&profile).map(|()| bundles));
    match result {
        Ok(bundles) => {
            for bundle in &bundles {
                println!("packaged {}", bundle.display());
            }
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("dist: {error}");
            ExitCode::FAILURE
        }
    }
}
```

- [ ] **Step 5: Run to verify they pass, then walk it through by hand**

Run: `cargo test -p infamous-cli -p xtask` — Expected: PASS.

Manual end-to-end check (record the output in the ledger note; it is the only test of the real wiring):

```bash
cargo xtask dist --profile dev
env HOME=(mktemp -d) target/debug/infamous-audio plugin list
```
Expected: a line `com.hai-fai.infamous.compressor  available  Infamous Compressor <version>`. Then
`mv target/debug/infamous-plugin-scan /tmp/ && env HOME=(mktemp -d) target/debug/infamous-audio plugin list`
must stop with `the plugin scan helper is missing` (restore the file afterwards).

- [ ] **Step 6: Gate and commit**

```bash
mise run rs-check
git add apps/cli xtask
git commit -m "feat(cli): locate the scan helper and bundles reliably and add cargo xtask dist"
```

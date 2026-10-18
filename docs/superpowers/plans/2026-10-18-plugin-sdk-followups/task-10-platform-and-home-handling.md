# Task 10 — M15 and M8 (HOME): no silent Linux fallthrough, and `logs` does not need `HOME`

> Task 10 of the plugin SDK follow-ups plan. Read [`shared-constraints.md`](shared-constraints.md) first.
>
> **Depends on:** Task 0 · **Can run in parallel with:** 1, 2, 4–9 (not with 11, 12: same function and test file in `apps/cli`) · **Shared files (append conflicts possible):** `apps/cli/src/main.rs`, `apps/cli/tests/cli.rs` (Tasks 3, 11, 12), `crates/adapters/plugins/src/layout.rs`, `crates/adapters/plugins/src/lib.rs` (one `pub use` line; Task 2 adds a `mod` line)
> **Gates sub-project 4:** no

Two small honesty fixes in the CLI's wiring:

**M15.** `PluginDirs::for_os(os, …)` returns the Linux layout for *any* `os` other than `"macos"`, so a Windows
build would quietly look for plugins in `~/.local/share` (and `/usr/lib/clap`). The platform table is
explicit now: `"linux"` and `"macos"` are supported, everything else is an error the CLI reports. (Windows
support is a later sub-project; this only stops the silent wrong answer.)

**M8, HOME part.** `run()` demands `HOME` for *every* command because it builds the plugin folders before it
knows which command runs. `infamous-audio logs query --log-dir /var/log/x` therefore fails in a service or
container without `HOME`, although nothing in it needs a home directory. The `logs` commands use the inert
read-only catalog, which never touches the filesystem; they get empty plugin folders. Only the `plugin`
commands need `HOME`, and they say so.

**Files:**
- Modify: `crates/adapters/plugins/src/layout.rs` (`for_os` returns `Result`, `UnsupportedPlatform`, tests)
- Modify: `crates/adapters/plugins/src/lib.rs` (re-export), `crates/adapters/plugins/tests/real_helper.rs:~84,~205` only if they call `for_os` (they build `PluginDirs` by literal — check with `grep -n for_os`)
- Modify: `apps/cli/src/main.rs:~230-275` (`run`, new `catalog_config`)
- Test: `layout.rs` `mod tests`, `apps/cli/tests/cli.rs`

**Interfaces:**
- Consumes: `PluginDirs { managed, state_file, third_party }` (public fields).
- Produces: `PluginDirs::for_os(os: &str, home: &Path, xdg_data_home: Option<&Path>, xdg_config_home: Option<&Path>) -> Result<PluginDirs, UnsupportedPlatform>`; `pub struct UnsupportedPlatform(pub String)` (`Debug, Clone, PartialEq, Eq`, `thiserror::Error`); private `fn catalog_config(command: &TopLevel, bundled: Option<&Path>, allow_third_party: bool, exe_dir: &Path) -> anyhow::Result<CatalogConfig>` in the CLI.

- [ ] **Step 1: Write the failing tests**

`layout.rs` — change the three existing tests to `.unwrap()` the result (they call
`PluginDirs::for_os("linux" | "macos", …)`) and add:

```rust
    /// Review finding M15: an unknown operating system is refused, not given Linux paths.
    #[test]
    fn an_unsupported_operating_system_is_an_error() {
        let error = PluginDirs::for_os("windows", Path::new("C:/Users/u"), None, None).unwrap_err();
        assert_eq!(error, UnsupportedPlatform("windows".to_owned()));
        assert!(error.to_string().contains("windows"), "{error}");
        assert!(error.to_string().contains("linux"), "the message lists what is supported");
    }
```

`apps/cli/tests/cli.rs` — add:

```rust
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
```

(`Command` is `std::process::Command`, already imported in that file.)

- [ ] **Step 2: Run to verify they fail**

Run: `cargo test -p infamous-adapter-plugins --lib layout && cargo test -p infamous-cli --test cli logs_do_not_need`
Expected: `layout` FAILS to compile (`UnsupportedPlatform` not found; `for_os` returns a value, not a `Result`);
the CLI test FAILS with `cannot determine the home directory (HOME is not set)` on stderr. (The second CLI
test already passes: it is a guard that the message is kept.)

- [ ] **Step 3: Implement**

`layout.rs`:

```rust
/// The operating system has no defined plugin folders yet.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("plugin folders are not defined for the operating system {0:?} (supported: linux, macos)")]
pub struct UnsupportedPlatform(pub String);
```

and `for_os` becomes

```rust
    pub fn for_os(
        os: &str,
        home: &Path,
        xdg_data_home: Option<&Path>,
        xdg_config_home: Option<&Path>,
    ) -> Result<Self, UnsupportedPlatform> {
        match os {
            "macos" => {
                let support = home.join("Library/Application Support/infamous-audio");
                Ok(Self {
                    managed: support.join("plugins"),
                    state_file: support.join("plugins-state.json"),
                    third_party: vec![
                        home.join("Library/Audio/Plug-Ins/CLAP"),
                        PathBuf::from("/Library/Audio/Plug-Ins/CLAP"),
                    ],
                })
            }
            "linux" => {
                let data = absolute(xdg_data_home)
                    .map_or_else(|| home.join(".local/share"), Path::to_path_buf)
                    .join("infamous-audio");
                let config = absolute(xdg_config_home)
                    .map_or_else(|| home.join(".config"), Path::to_path_buf)
                    .join("infamous-audio");
                Ok(Self {
                    managed: data.join("plugins"),
                    state_file: config.join("plugins-state.json"),
                    third_party: vec![
                        home.join(".clap"),
                        PathBuf::from("/usr/lib/clap"),
                        PathBuf::from("/usr/local/lib/clap"),
                    ],
                })
            }
            other => Err(UnsupportedPlatform(other.to_owned())),
        }
    }
```

Fix its doc comment ("`"linux"` or `"macos"`; any other value is an error"). `lib.rs`:
`pub use layout::{PluginDirs, UnsupportedPlatform};`.

CLI `main.rs`: delete the `let bundled = …` and `let home = …` / `let dirs = …` statements in `run` and
the literal `CatalogConfig { … }`; replace by

```rust
    let catalog_config = catalog_config(
        &cli.command,
        cli.bundled_plugins.as_deref(),
        cli.allow_third_party,
        &exe_dir,
    )?;
```

(`catalog_config` shadows nothing: it is a function, the local has the same name — rename the local to
`config` if clippy objects.) Add:

```rust
/// Where the catalog looks. Only the `plugin` commands read the plugin folders, so only they need
/// a home directory; the `logs` commands get the inert read-only catalog, which is never asked
/// anything, and therefore empty folders.
fn catalog_config(
    command: &TopLevel,
    bundled: Option<&Path>,
    allow_third_party: bool,
    exe_dir: &Path,
) -> anyhow::Result<CatalogConfig> {
    let bundled_dir = bundled.map_or_else(|| exe_dir.join("plugins"), Path::to_path_buf);
    let dirs = match command {
        TopLevel::Plugin(_) => {
            let home = std::env::var("HOME")
                .ok()
                .filter(|value| !value.is_empty())
                .context("cannot determine the home directory (HOME is not set)")?;
            PluginDirs::for_os(
                std::env::consts::OS,
                Path::new(&home),
                std::env::var_os("XDG_DATA_HOME").map(PathBuf::from).as_deref(),
                std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).as_deref(),
            )?
        }
        TopLevel::Logs(_) => PluginDirs {
            managed: PathBuf::new(),
            state_file: PathBuf::new(),
            third_party: Vec::new(),
        },
    };
    Ok(CatalogConfig {
        bundled_dir,
        dirs,
        allow_third_party,
    })
}
```

(Task 11 replaces the one `bundled_dir` line with the layout resolution; leave a one-line `bundled_dir`
binding so that diff is small.)

- [ ] **Step 4: Run to verify they pass**

Run: `cargo test -p infamous-adapter-plugins -p infamous-cli`
Expected: PASS (the `real_helper` tests build `PluginDirs` by literal and are unaffected; if a test or the
app-shell plan calls `for_os`, add `.unwrap()` there).

- [ ] **Step 5: Gate and commit**

```bash
mise run rs-check
git add crates/adapters/plugins apps/cli
git commit -m "fix(cli): refuse unknown platforms and let logs run without HOME"
```

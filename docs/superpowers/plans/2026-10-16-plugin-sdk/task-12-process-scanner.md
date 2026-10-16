# Task 12 — Crash-isolated `ProcessScanner`

> This is Task 12 of the plugin SDK plan. Tasks run test-first, in order. Global constraints,
> design decisions, review focus and the file structure live in
> [`shared-constraints.md`](shared-constraints.md); the index and the orchestrator prompt are
> [`README.md`](README.md).

### Task 12: `ProcessScanner` — scanning untrusted bundles in a helper process

**Files:**
- Create: `crates/adapters/plugins/src/process_scanner.rs`
- Modify: `crates/adapters/plugins/src/lib.rs`
- Complete: `crates/adapters/plugins/tests/real_helper.rs` (written in Task 11, which could not
  compile it — see the ordering note there; this task is what makes it build and run)

**Interfaces:**
- Consumes: `crate::scanner::{BundleScanner, ScanError, ScannedPlugin, parse_report}` (Task 10),
  `std::process`, `std::thread`; the integration test also uses the whole Task 10 surface,
  `infamous_application::{PluginCatalog, PluginLocator, PluginStatus}` and
  `infamous_domain::PluginId`.
- Produces (`infamous-adapter-plugins`):
  - `DEFAULT_SCAN_TIMEOUT: Duration = Duration::from_secs(10)`.
  - `ProcessScanner::new(program: impl Into<PathBuf>)`, `with_leading_args(self, Vec<OsString>)`,
    `with_timeout(self, Duration)`.
  - `impl BundleScanner for ProcessScanner`, so the scanner plugs straight into
    `FolderCatalog::open`.

**Two scanners, one trait.** Task 10 created `src/scanner.rs`: the `BundleScanner` trait, the
`ScannedPlugin`/`ScanReport` shapes and `parse_report`, which turns the helper's JSON into plugin
descriptors. That file is the *in-process* half — the catalogue's vocabulary, testable with a fake.
This task adds `src/process_scanner.rs`, the *out-of-process* half: the same trait implemented by
running `infamous-plugin-scan <bundle>` (Task 9) as a child process and reading its report. The
catalogue never learns which one it was given, which is exactly why the hostile-bundle tests can
run against the real thing.

**How a scan is protected.** Third-party bundles execute arbitrary code, so design decision D5
puts them behind a process boundary:

- the helper is spawned with stdin closed, stdout and stderr piped;
- both pipes are drained on their own threads from the moment of the spawn, so a helper that
  prints megabytes cannot block on a full pipe while the parent waits for it;
- the parent polls `try_wait` every 5 ms and, once `timeout` (10 s by default) has passed, kills
  the child, reaps it and returns an error — a hanging helper costs the timeout, not the
  application;
- a non-zero exit is reported as a `ScanError` carrying the last non-empty stderr line, which is
  where `infamous-plugin-scan` puts its reason;
- nothing panics: a missing binary, a failing `wait` and a killed thread all become
  `ScanError(pub String)`, the typed error the catalogue stores in `PluginStatus::Broken`.

Review focus item 1 lands in this file. The names `shared-constraints.md` gives —
`a_hanging_helper_is_killed_and_the_scan_fails` and `a_crashing_helper_does_not_take_the_app_down`
— are these tests: `a_hanging_helper_is_killed_after_the_timeout` and
`a_crashing_helper_is_an_error_not_a_crash`. `noisy_stderr_does_not_block_the_helper` is the drain
test. Use the names in the file; the other pair is the review document's shorthand for the same
three tests.

**Ordering.** `tests/real_helper.rs` is the only test in this crate that touches real binaries: it
builds `infamous-plugin-scan` from the engine adapter (Task 9) and the real compressor plugin
(Task 7), puts the compressor into a bundled folder with a matching `manifest.json`, and drives
the whole path — `FolderCatalog` (Task 11) with a real `ProcessScanner` — from `Available` through
`install` and `set_enabled` to `locate`. This task therefore needs Tasks 7, 9, 10 and 11 to be done.
Its unit tests need none of that: they are `#[cfg(all(test, unix))]` and drive `sh` scripts, so
they run on any machine with a POSIX shell.

- [ ] **Step 1: Write the failing tests**

Create `crates/adapters/plugins/src/process_scanner.rs` with **only** its test module (the
implementation is Step 3). The two raw strings below are split across lines on purpose: as one
line each they are 130 and 136 characters. A newline inside the shell's single quotes is JSON
whitespace, so the report the helper prints is unchanged:

```rust
#[cfg(all(test, unix))]
mod tests {
    use super::*;

    /// A scanner whose "helper" is `sh -c <script> sh <bundle>`.
    fn shell(script: &str) -> ProcessScanner {
        ProcessScanner::new("sh").with_leading_args(vec!["-c".into(), script.into(), "sh".into()])
    }

    #[test]
    fn a_good_report_is_parsed() {
        let scanner = shell(
            r#"echo '{"schema":1,"plugins":[{"id":"a","name":"A","vendor":"","version":"1",
"description":null,"features":[]}]}'"#,
        );
        let plugins = scanner.scan(Path::new("x.clap")).unwrap();
        assert_eq!(plugins[0].id, "a");
    }

    #[test]
    fn the_bundle_path_is_the_last_argument() {
        let scanner = shell(
            r#"printf '{"schema":1,"plugins":[{"id":"%s","name":"","vendor":"","version":"",
"description":null,"features":[]}]}' "$1""#,
        );
        let plugins = scanner.scan(Path::new("bundle.clap")).unwrap();
        assert_eq!(plugins[0].id, "bundle.clap");
    }

    #[test]
    fn a_failing_helper_reports_its_last_stderr_line() {
        let scanner = shell("echo first >&2; echo cannot load it >&2; exit 1");
        let error = scanner.scan(Path::new("x.clap")).unwrap_err();
        assert!(error.0.contains("cannot load it"), "{error}");
    }

    #[test]
    fn a_crashing_helper_is_an_error_not_a_crash() {
        let scanner = shell("kill -SEGV $$");
        let error = scanner.scan(Path::new("x.clap")).unwrap_err();
        assert!(error.0.contains("the scan failed"), "{error}");
    }

    #[test]
    fn a_hanging_helper_is_killed_after_the_timeout() {
        let scanner = shell("sleep 30").with_timeout(Duration::from_millis(200));
        let started = Instant::now();
        let error = scanner.scan(Path::new("x.clap")).unwrap_err();
        assert!(error.0.contains("longer than"), "{error}");
        assert!(started.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn a_missing_program_is_an_error() {
        let scanner = ProcessScanner::new("/nonexistent/helper");
        assert!(scanner.scan(Path::new("x.clap")).is_err());
    }

    #[test]
    fn noisy_stderr_does_not_block_the_helper() {
        let scanner = shell(r#"head -c 300000 /dev/zero >&2; echo '{"schema":1,"plugins":[]}'"#);
        assert_eq!(scanner.scan(Path::new("x.clap")).unwrap(), vec![]);
    }
}
```

Task 11 wrote `crates/adapters/plugins/tests/real_helper.rs` but could not compile it, because it needs `ProcessScanner`. This task is what makes it build. The file already names `ProcessScanner` as a `BundleScanner`, so the Step 2 run below now reaches it.

```rust
//! The catalog with the real scan helper and the real compressor plugin.

#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

use std::fs;
use std::path::PathBuf;
use std::process::Command;

use infamous_adapter_plugins::{
    CatalogConfig, FolderCatalog, MANIFEST_FILE, Manifest, ManifestEntry, PluginDirs,
    ProcessScanner, hash_bundle,
};
use infamous_application::{PluginCatalog, PluginLocator, PluginStatus};
use infamous_domain::PluginId;

/// Runs `cargo build` for `package` and returns the first artifact file for which `pick` is true.
fn build_artifact(args: &[&str], pick: impl Fn(&serde_json::Value) -> Option<PathBuf>) -> PathBuf {
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".to_owned());
    let output = Command::new(cargo)
        .args(["build", "--quiet", "--message-format=json"])
        .args(args)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok())
        .filter(|m| m["reason"] == "compiler-artifact")
        .find_map(|m| pick(&m))
        .expect("cargo reported no matching artifact")
}

fn helper_binary() -> PathBuf {
    build_artifact(
        &[
            "-p",
            "infamous-adapter-engine",
            "--bin",
            "infamous-plugin-scan",
        ],
        |m| m["executable"].as_str().map(PathBuf::from),
    )
}

fn compressor_library() -> PathBuf {
    build_artifact(&["-p", "infamous-plugin-compressor"], |m| {
        m["package_id"]
            .as_str()
            .filter(|id| id.contains("infamous-plugin-compressor"))?;
        m["filenames"]
            .as_array()?
            .iter()
            .filter_map(|f| f.as_str().map(PathBuf::from))
            .find(|f| matches!(f.extension().and_then(|e| e.to_str()), Some("so" | "dylib")))
    })
}

#[test]
fn the_real_compressor_goes_from_available_to_locatable() {
    let dir = tempfile::tempdir().unwrap();
    let bundled = dir.path().join("bundled");
    fs::create_dir_all(&bundled).unwrap();
    let bundle = bundled.join("infamous-compressor.clap");
    fs::copy(compressor_library(), &bundle).unwrap();
    let manifest = Manifest {
        schema: Manifest::SCHEMA,
        plugins: vec![ManifestEntry {
            file: "infamous-compressor.clap".into(),
            sha256: hash_bundle(&bundle).unwrap(),
            id: "com.hai-fai.infamous.compressor".into(),
            version: env!("CARGO_PKG_VERSION").into(),
        }],
    };
    fs::write(
        bundled.join(MANIFEST_FILE),
        serde_json::to_vec(&manifest).unwrap(),
    )
    .unwrap();

    let config = CatalogConfig {
        bundled_dir: bundled,
        dirs: PluginDirs {
            managed: dir.path().join("managed"),
            state_file: dir.path().join("state.json"),
            third_party: vec![],
        },
        allow_third_party: false,
    };
    let catalog =
        FolderCatalog::open(config, Box::new(ProcessScanner::new(helper_binary()))).unwrap();

    let id = PluginId("com.hai-fai.infamous.compressor".into());
    let info = catalog.list().into_iter().next().expect("one plugin");
    assert_eq!(info.id, id);
    assert_eq!(info.name, "Infamous Compressor");
    assert_eq!(info.status, PluginStatus::Available);

    catalog.install(&id).unwrap();
    catalog.set_enabled(&id, true).unwrap();
    let location = catalog.locate(&id).unwrap();
    assert!(location.path.ends_with("managed/infamous-compressor.clap"));
}
```

In `crates/adapters/plugins/src/lib.rs`, add `mod process_scanner;` after `mod manifest;`, and add
the re-export between `manifest` and `scanner`, keeping both lists alphabetical:

```rust
mod catalog;
mod layout;
mod manifest;
mod process_scanner;
mod scanner;
mod state;
```

```rust
pub use catalog::{CatalogConfig, FolderCatalog};
pub use layout::PluginDirs;
pub use manifest::{MANIFEST_FILE, Manifest, ManifestEntry, hash_bundle};
pub use process_scanner::{DEFAULT_SCAN_TIMEOUT, ProcessScanner};
pub use scanner::{BundleScanner, ScanError, ScanReport, ScannedPlugin, parse_report};
```

- [ ] **Step 2: Run to verify failure**

Run: `cargo test -p infamous-adapter-plugins`
Expected: FAIL to compile. `lib.rs` re-exports `DEFAULT_SCAN_TIMEOUT` and `ProcessScanner`, which
`process_scanner.rs` does not define yet, and `real_helper.rs` names both plus `ProcessScanner` as
a `BundleScanner`.

- [ ] **Step 3: Implement**

`crates/adapters/plugins/src/process_scanner.rs`, above the tests:

```rust
//! Scans a bundle in a helper process, so a plugin that crashes or hangs while loading cannot
//! take the application down.

use std::ffi::OsString;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use crate::scanner::{BundleScanner, ScanError, ScannedPlugin, parse_report};

/// How long a scan may take before the helper is killed.
pub const DEFAULT_SCAN_TIMEOUT: Duration = Duration::from_secs(10);

/// Runs `<program> <leading args> <bundle>` and reads the JSON report from its standard output.
#[derive(Debug, Clone)]
pub struct ProcessScanner {
    program: PathBuf,
    leading_args: Vec<OsString>,
    timeout: Duration,
}

impl ProcessScanner {
    /// A scanner that runs the helper binary `program` (`infamous-plugin-scan`).
    pub fn new(program: impl Into<PathBuf>) -> Self {
        Self {
            program: program.into(),
            leading_args: Vec::new(),
            timeout: DEFAULT_SCAN_TIMEOUT,
        }
    }

    /// Arguments placed before the bundle path.
    pub fn with_leading_args(mut self, args: Vec<OsString>) -> Self {
        self.leading_args = args;
        self
    }

    /// Replaces the time limit.
    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }
}

/// Reads a pipe to its end on its own thread, so a chatty helper never blocks on a full pipe.
fn drain(mut pipe: impl Read + Send + 'static) -> thread::JoinHandle<Vec<u8>> {
    thread::spawn(move || {
        let mut bytes = Vec::new();
        let _ = pipe.read_to_end(&mut bytes);
        bytes
    })
}

fn last_line(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes)
        .lines()
        .rfind(|l| !l.trim().is_empty())
        .unwrap_or("no message")
        .to_owned()
}

impl BundleScanner for ProcessScanner {
    fn scan(&self, bundle: &Path) -> Result<Vec<ScannedPlugin>, ScanError> {
        let mut child = Command::new(&self.program)
            .args(&self.leading_args)
            .arg(bundle)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| ScanError(format!("cannot start {}: {e}", self.program.display())))?;
        let stdout = child.stdout.take().map(drain);
        let stderr = child.stderr.take().map(drain);
        let started = Instant::now();
        let status = loop {
            match child.try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) if started.elapsed() >= self.timeout => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(ScanError(format!(
                        "the scan took longer than {} s and was stopped",
                        self.timeout.as_secs_f32()
                    )));
                }
                Ok(None) => thread::sleep(Duration::from_millis(5)),
                Err(e) => return Err(ScanError(format!("cannot wait for the scan: {e}"))),
            }
        };
        let out = stdout.and_then(|h| h.join().ok()).unwrap_or_default();
        let err = stderr.and_then(|h| h.join().ok()).unwrap_or_default();
        if !status.success() {
            return Err(ScanError(format!(
                "the scan failed ({status}): {}",
                last_line(&err)
            )));
        }
        parse_report(&out)
    }
}
```

Nothing here allocates on an audio thread, locks anything the engine holds, or can outlive the
timeout: the child is killed *and* reaped, and the drain threads end when the pipes close, which
the kill guarantees.

- [ ] **Step 4: Run to verify they pass**

Run: `cargo test -p infamous-adapter-plugins`
Expected: PASS. The seven `sh`-driven unit tests run first; `the_real_compressor_goes_from_
available_to_locatable` builds `infamous-plugin-scan` and the compressor library, so it is the
slowest test of the crate and the only one that needs those two tasks' output.

- [ ] **Step 5: Lint and commit**

Run: `cargo clippy --workspace --all-targets --all-features -- -D warnings`, then
`cargo fmt --all --check`, `cargo xtask arch-check` and `mise run rs-check`.
Expected: clean. The unit tests are `unix`-gated and `tests/real_helper.rs` opens with
`#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]`, because `clippy.toml`
exempts `#[test]` functions but not the helper functions of an integration test.

```bash
git add crates/adapters/plugins
git commit -m "feat(plugins): scan bundles in a helper process with a hard timeout"
```

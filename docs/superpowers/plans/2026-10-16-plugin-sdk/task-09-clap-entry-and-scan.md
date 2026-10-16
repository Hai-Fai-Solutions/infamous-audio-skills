# Task 9 — CLAP entry loading, descriptors and the scan helper

> This is Task 9 of the plugin SDK plan. Tasks run test-first, in order. Global constraints,
> design decisions, review focus and the file structure live in
> [`shared-constraints.md`](shared-constraints.md); the index and the orchestrator prompt are
> [`README.md`](README.md).

### Task 9: CLAP entry loading, descriptors, `infamous-plugin-scan`

**Files:**
- Create: `crates/adapters/engine/src/clap/mod.rs`, `crates/adapters/engine/src/clap/entry.rs`,
  `crates/adapters/engine/src/bin/infamous-plugin-scan.rs`,
  `crates/adapters/engine/tests/clap_scan.rs`,
  `crates/adapters/engine/tests/support/mod.rs`
- Modify: `Cargo.toml` (workspace dependencies), `crates/adapters/engine/Cargo.toml`,
  `crates/adapters/engine/src/lib.rs`

**Interfaces:**
- Consumes: `clack_host::prelude::PluginEntry` (`clack-host = "0.2"`; `clack-extensions = "0.2"`
  with features `clack-host`, `audio-ports`, `audio-ports-config`, `latency`, `params`, `state` —
  the extensions are hosted from Task 13 on, but are pinned here), `serde = { version = "1",
  features = ["derive"] }`, `serde_json`, `thiserror`; `tempfile` as a dev-dependency. Both
  integration tests build the compressor (Task 7) and the test fixture (Task 8) plugins, so both
  must already exist.
- Produces (`infamous-adapter-engine`):
  - `scan_bundle(path: &Path) -> Result<ScanReport, ClapError>`.
  - `ClapError::{Load { path: PathBuf, message: String }, NoFactory(PathBuf)}` (`thiserror`).
  - `ScannedPlugin { id, name, vendor, version: String, description: Option<String>, features:
    Vec<String> }` and `ScanReport { schema: u32, plugins: Vec<ScannedPlugin> }` with
    `ScanReport::SCHEMA: u32 = 1`, both `Serialize + Deserialize`. That JSON is the contract
    between this helper and the report parsing in Task 10, and between it and `ProcessScanner` in Task 12.
  - crate-private items Tasks 13 and 14 are written against: `MAX_FRAMES = 4_096`,
    `MAX_CHANNELS = 2`, `CHANGE_QUEUE = 256`, `EVENT_CAPACITY = 256` and
    `struct ParamChange { id: u32, value: f64 }`.
  - the binary `infamous-plugin-scan <bundle>`: one line of JSON on stdout and exit 0, or the
    reason on stderr and exit 1 (exit 2 when called without an argument).
  - the test helpers `support::plugin_library(package: &str) -> PathBuf`,
    `support::compressor() -> PathBuf` and `support::fixture() -> PathBuf`.

**`unsafe` is allowed in exactly one file.** `shared-constraints.md` forbids `unsafe_code`
workspace-wide and makes `crates/adapters/engine/src/clap/entry.rs` the single exception: loading
a shared library runs its initialisers, which no safe API can vouch for. Two changes make that
exception real. The workspace sets `unsafe_code = "forbid"`, and a forbid cannot be undone inside
a module, so the engine crate repeats the workspace lints with `unsafe_code = "deny"` (below) —
the only crate that does. `entry.rs` then opens with `#![allow(unsafe_code)]` and carries the
SAFETY comment you can see in Step 3. No other file of this crate, and nothing else in this plan,
may use `unsafe` or carry that allow.

`clap/mod.rs` also holds the queue and buffer sizes from the shared channel model, because Tasks
13 and 14 are written against them. Nothing in the crate uses them until Task 13, and
`clippy -- -D warnings` treats "never used" as an error, so each item carries `#[allow(dead_code)]`
with a note. The allows cost nothing and can be deleted at the first use.

`tests/support/mod.rs` is shared test support — the file structure in `shared-constraints.md`
lists it under Task 13. This task creates only the three functions `clap_scan.rs` needs; later
tasks append the locator and the engine helpers, which is why the file starts with
`#![allow(dead_code, …)]`. Do not write those helpers now: their types do not exist yet.

- [ ] **Step 1: Write the failing tests**

Create `crates/adapters/engine/src/clap/mod.rs`:

```rust
//! CLAP plugin hosting: loading bundles, reading descriptors and running plugin instances as
//! effects of the engine.
//!
//! A plugin instance is split in two. [`effect::ClapEffect`] runs on the audio thread and only
//! ever sees preallocated buffers and a lock-free queue of parameter changes.
//! [`control::ClapControl`] stays on the thread that created the instance (the CLAP main thread)
//! and handles parameters, state and requests from the plugin. A plugin that cannot be loaded is
//! replaced by a pass-through that keeps its saved state ([`placeholder`]).

mod entry;

pub use entry::{ClapError, ScanReport, ScannedPlugin, scan_bundle};

// Tasks 13 and 14 are written against these; nothing in the crate uses them until then, and
// `clippy -- -D warnings` reports "never used" as an error.
/// Largest block a plugin is activated for (the engine's maximum block).
#[allow(dead_code)]
pub(crate) const MAX_FRAMES: usize = 4_096;
/// Channels per main port the host supports.
#[allow(dead_code)]
pub(crate) const MAX_CHANNELS: usize = 2;
/// Parameter changes that can wait for the next block.
#[allow(dead_code)]
pub(crate) const CHANGE_QUEUE: usize = 256;
/// Most events handed to a plugin per block.
#[allow(dead_code)]
pub(crate) const EVENT_CAPACITY: usize = 256;

/// A parameter change travelling from the control to the audio thread.
#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct ParamChange {
    /// CLAP parameter id.
    pub id: u32,
    /// New value in the plugin's units.
    pub value: f64,
}
```

Tasks 13, 14 and 16 add `mod control;`, `mod effect;`, `mod factory;`, `mod host;`,
`mod layout;`, `mod placeholder;` and `pub use factory::ClapEffectResolver;` to this file. Only
`mod entry;` belongs to this task: never declare a module whose file does not exist yet. The three
intra-doc links in the module comment resolve once those modules land; `cargo doc` is not part of
`mise run rs-check`, so they are inert until then.

Create `crates/adapters/engine/src/clap/entry.rs` with **only** its test module for now (the
implementation is Step 3):

```rust
//! Loading CLAP bundles and reading their plugin descriptors.
//!
//! This is the only module of the crate that is allowed to use `unsafe` code: loading a shared
//! library runs its initialisers, which no safe API can vouch for.

#![allow(unsafe_code)]

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_file_is_a_load_error() {
        let error = scan_bundle(Path::new("/nonexistent/none.clap")).unwrap_err();
        assert!(matches!(error, ClapError::Load { .. }), "{error}");
    }

    #[test]
    fn a_file_that_is_not_a_library_is_a_load_error() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("fake.clap");
        std::fs::write(&path, b"this is not a shared library").unwrap();
        assert!(matches!(scan_bundle(&path), Err(ClapError::Load { .. })));
    }

    #[test]
    fn the_report_round_trips_through_json() {
        let report = ScanReport {
            schema: ScanReport::SCHEMA,
            plugins: vec![ScannedPlugin {
                id: "a.b".into(),
                name: "B".into(),
                vendor: String::new(),
                version: "1".into(),
                description: None,
                features: vec!["audio-effect".into()],
            }],
        };
        let json = serde_json::to_string(&report).unwrap();
        assert_eq!(serde_json::from_str::<ScanReport>(&json).unwrap(), report);
    }
}
```

Create `crates/adapters/engine/tests/support/mod.rs` (shared with the later CLAP test files — see
the note above; write exactly this and let the later tasks extend it):

```rust
//! Helpers shared by the integration tests that need a real CLAP plugin.

#![allow(dead_code, clippy::expect_used, clippy::panic, clippy::unwrap_used)]

use std::collections::HashMap;
use std::path::PathBuf;
use std::process::Command;
use std::sync::{Mutex, OnceLock};

/// Builds `package` (a workspace crate with a `cdylib` target) once per test binary and returns
/// the path of the shared library. Cargo's own JSON output names the file, so a custom target
/// directory or the platform's file extension need no special handling.
pub fn plugin_library(package: &str) -> PathBuf {
    static BUILT: OnceLock<Mutex<HashMap<String, PathBuf>>> = OnceLock::new();
    let mut built = BUILT
        .get_or_init(Mutex::default)
        .lock()
        .expect("plugin build lock");
    if let Some(path) = built.get(package) {
        return path.clone();
    }
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".to_owned());
    let output = Command::new(cargo)
        .args(["build", "--quiet", "--message-format=json", "-p", package])
        .output()
        .expect("run cargo build");
    assert!(
        output.status.success(),
        "building {package} failed:\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let path = String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
        .filter(|m| m["reason"] == "compiler-artifact")
        .filter(|m| {
            m["package_id"]
                .as_str()
                .is_some_and(|id| id.contains(package))
        })
        .flat_map(|m| m["filenames"].as_array().cloned().unwrap_or_default())
        .filter_map(|f| f.as_str().map(PathBuf::from))
        .find(|f| {
            matches!(
                f.extension().and_then(|e| e.to_str()),
                Some("so" | "dylib" | "dll")
            )
        })
        .unwrap_or_else(|| panic!("{package} produced no shared library"));
    built.insert(package.to_owned(), path.clone());
    path
}

/// The compressor plugin library.
pub fn compressor() -> PathBuf {
    plugin_library("infamous-plugin-compressor")
}

/// The test fixture plugin library (gain, latency, failure switch).
pub fn fixture() -> PathBuf {
    plugin_library("infamous-plugin-fixture")
}
```

Create `crates/adapters/engine/tests/clap_scan.rs`:

```rust
//! Reading the descriptors of the real plugins, in process and through the helper binary.

#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

mod support;

use std::process::Command;

use infamous_adapter_engine::{ScanReport, scan_bundle};

#[test]
fn the_compressor_describes_itself() {
    let report = scan_bundle(&support::compressor()).unwrap();
    assert_eq!(report.schema, ScanReport::SCHEMA);
    let [plugin] = report.plugins.as_slice() else {
        panic!("expected one plugin, got {:?}", report.plugins);
    };
    assert_eq!(plugin.id, "com.hai-fai.infamous.compressor");
    assert_eq!(plugin.name, "Infamous Compressor");
    assert_eq!(plugin.vendor, "Hai-Fai Solutions");
    assert!(plugin.features.iter().any(|f| f == "audio-effect"));
    assert!(plugin.features.iter().any(|f| f == "compressor"));
}

#[test]
fn the_helper_binary_prints_the_report_as_json() {
    let output = Command::new(env!("CARGO_BIN_EXE_infamous-plugin-scan"))
        .arg(support::fixture())
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let report: ScanReport = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report.plugins[0].id, "com.hai-fai.infamous.test-fixture");
}

#[test]
fn the_helper_binary_fails_cleanly_on_a_bad_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("broken.clap");
    std::fs::write(&path, b"not a library").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_infamous-plugin-scan"))
        .arg(&path)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&output.stderr).contains("cannot load"));
}
```

Add the three workspace dependencies in the root `Cargo.toml`, between `anyhow` and
`assert_no_alloc` (the file keeps its dependencies alphabetical):

```toml
anyhow = "1"
clack-extensions = { version = "0.2", features = ["clack-host", "audio-ports", "audio-ports-config", "latency", "params", "state"] }
clack-host = "0.2"
assert_no_alloc = "1.1"
```

and, between `rtrb` and `serde_json`, `serde = { version = "1", features = ["derive"] }`.

In `crates/adapters/engine/Cargo.toml`, the `[dependencies]` block becomes:

```toml
[dependencies]
clack-extensions.workspace = true
clack-host.workspace = true
cpal.workspace = true
infamous-application.workspace = true
infamous-domain.workspace = true
infamous-dsp.workspace = true
infamous-units.workspace = true
rubato.workspace = true
rtrb.workspace = true
serde.workspace = true
serde_json.workspace = true
thiserror.workspace = true
tracing.workspace = true
```

`serde_json` moves out of `[dev-dependencies]` (the scan report is built in non-test code), which
leaves that block as:

```toml
[dev-dependencies]
assert_no_alloc.workspace = true
hound.workspace = true
tempfile.workspace = true
```

and `[lints] workspace = true` is replaced by the same list with the one difference that makes the
`unsafe` exception possible — `unsafe_code` is `deny`, not `forbid`:

```toml
# The workspace lints, except that `unsafe_code` is `deny` instead of `forbid`: the CLAP host
# loads shared libraries, which is `unsafe` in clack. The only `#[allow(unsafe_code)]` is in
# `src/clap/entry.rs`; keep it that way.
[lints.rust]
unsafe_code = "deny"
missing_docs = "warn"

[lints.clippy]
all = { level = "deny", priority = -1 }
unwrap_used = "deny"
expect_used = "deny"
panic = "deny"
todo = "deny"
dbg_macro = "deny"
print_stdout = "deny"
```

In `crates/adapters/engine/src/lib.rs`, add `mod clap;` after `mod chain;`, and add
`pub use clap::{ClapError, ScanReport, ScannedPlugin, scan_bundle};` after the `pub use
backend::{…};` block, keeping the alphabetical order of both lists.

- [ ] **Step 2: Run to verify failure**

Run: `cargo test -p infamous-adapter-engine`
Expected: FAIL to compile. The three entry tests and `clap_scan.rs` name `scan_bundle`,
`ScanReport`, `ScannedPlugin` and `ClapError`, which do not exist yet, and
`clap_scan.rs` also references `CARGO_BIN_EXE_infamous-plugin-scan`, which cargo only defines once
the binary target of Step 3 exists.

- [ ] **Step 3: Implement**

`crates/adapters/engine/src/clap/entry.rs`, above the tests written in Step 1:

```rust
use std::path::{Path, PathBuf};

use clack_host::prelude::PluginEntry;
use serde::{Deserialize, Serialize};

/// Why a bundle could not be loaded or read.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ClapError {
    /// The file is not a loadable CLAP bundle.
    #[error("cannot load {path}: {message}")]
    Load {
        /// The bundle.
        path: PathBuf,
        /// What went wrong.
        message: String,
    },
    /// The bundle loads but exposes no plugin factory.
    #[error("{0} has no plugin factory")]
    NoFactory(PathBuf),
}

/// What a bundle says about one of its plugins.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScannedPlugin {
    /// CLAP id, for example `com.hai-fai.infamous.compressor`.
    pub id: String,
    /// Display name.
    pub name: String,
    /// Vendor name; empty when the plugin gives none.
    pub vendor: String,
    /// Version string; empty when the plugin gives none.
    pub version: String,
    /// One-line description, if any.
    pub description: Option<String>,
    /// CLAP feature tags such as `audio-effect`.
    pub features: Vec<String>,
}

/// The output of the scan helper: one JSON object per bundle.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScanReport {
    /// Version of this format; bump when fields change meaning.
    pub schema: u32,
    /// The plugins of the bundle.
    pub plugins: Vec<ScannedPlugin>,
}

impl ScanReport {
    /// The current report format.
    pub const SCHEMA: u32 = 1;
}

/// Loads the bundle at `path`.
pub(crate) fn load_entry(path: &Path) -> Result<PluginEntry, ClapError> {
    // SAFETY: loading a CLAP bundle executes code from that file. The caller only passes paths
    // the plugin catalog resolved (first-party files verified by hash, or third-party files the
    // user enabled), and `scan_bundle` runs in a helper process for untrusted files.
    unsafe { PluginEntry::load(path) }.map_err(|e| ClapError::Load {
        path: path.to_path_buf(),
        message: e.to_string(),
    })
}

fn text(value: Option<&std::ffi::CStr>) -> String {
    value.map_or_else(String::new, |s| s.to_string_lossy().into_owned())
}

/// Reads the descriptors of every plugin in the bundle without creating an instance.
pub fn scan_bundle(path: &Path) -> Result<ScanReport, ClapError> {
    let entry = load_entry(path)?;
    let factory = entry
        .get_plugin_factory()
        .ok_or_else(|| ClapError::NoFactory(path.to_path_buf()))?;
    let plugins = factory
        .plugin_descriptors()
        .filter_map(|d| {
            let id = d.id()?.to_string_lossy().into_owned();
            Some(ScannedPlugin {
                name: d
                    .name()
                    .map_or_else(|| id.clone(), |n| n.to_string_lossy().into_owned()),
                id,
                vendor: text(d.vendor()),
                version: text(d.version()),
                description: d.description().map(|s| s.to_string_lossy().into_owned()),
                features: d
                    .features()
                    .map(|f| f.to_string_lossy().into_owned())
                    .collect(),
            })
        })
        .collect();
    Ok(ScanReport {
        schema: ScanReport::SCHEMA,
        plugins,
    })
}
```

Create `crates/adapters/engine/src/bin/infamous-plugin-scan.rs`:

```rust
//! Helper process that reads the plugin descriptors of one CLAP bundle.
//!
//! `infamous-plugin-scan <bundle>` prints a `ScanReport` as one line of JSON and exits 0, or
//! prints the reason on stderr and exits 1. Some plugins crash when loaded; running the scan in
//! its own process keeps the application alive when that happens.

// A command line tool reports to the terminal.
#![allow(clippy::print_stdout)]

use std::path::Path;
use std::process::ExitCode;

use infamous_adapter_engine::scan_bundle;

fn main() -> ExitCode {
    let Some(path) = std::env::args_os().nth(1) else {
        eprintln!("usage: infamous-plugin-scan <bundle>");
        return ExitCode::from(2);
    };
    match scan_bundle(Path::new(&path)) {
        Ok(report) => match serde_json::to_string(&report) {
            Ok(json) => {
                println!("{json}");
                ExitCode::SUCCESS
            }
            Err(error) => {
                eprintln!("cannot encode the report: {error}");
                ExitCode::FAILURE
            }
        },
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}
```

Cargo picks the binary target up from `src/bin/`; no `[[bin]]` section is needed.

- [ ] **Step 4: Run to verify they pass**

Run: `cargo test -p infamous-adapter-engine`
Expected: PASS. The library gains `a_missing_file_is_a_load_error`,
`a_file_that_is_not_a_library_is_a_load_error`, `the_report_round_trips_through_json`; the
`clap_scan` binary gains `the_compressor_describes_itself`,
`the_helper_binary_prints_the_report_as_json`, `the_helper_binary_fails_cleanly_on_a_bad_file`.
Both plugin builds in `support` happen once per test binary.

- [ ] **Step 5: Lint and commit**

Run: `cargo clippy --workspace --all-targets --all-features -- -D warnings`, then
`cargo fmt --all --check`, `cargo xtask arch-check`, `cargo deny check` and `mise run rs-check`.
Expected: clean. Two new third-party crates are pinned by `shared-constraints.md`
(`clack-host` and `clack-extensions`, MIT/Apache-2.0), so `cargo deny check` is part of the gate.

```bash
git add Cargo.toml Cargo.lock crates/adapters/engine
git commit -m "feat(engine): load CLAP bundles, read descriptors and add the scan helper"
```

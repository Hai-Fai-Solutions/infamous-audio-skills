# Rust Workspace Foundation (Sub-project 0) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Create the Rust workspace that every later sub-project builds on: layered crates with
enforced dependency rules, licence policy, lint rules, CI on Linux and macOS, structured logging
with runtime-changeable settings, the command layer with its middleware chain, opt-in
OpenTelemetry export, and a small `infamous-audio` CLI that proves the whole path end to end.

**Architecture:** Clean architecture as separate crates (`domain`, `dsp`, `mir`, `application`,
`adapters/*`, `apps/*`). `cargo xtask arch-check` fails CI on any dependency edge not allowed by
spec section 1. The application layer owns commands, events, ports and middleware; the logging
adapter implements the `LogControl` and `LogStore` ports with `tracing`; the CLI is the first
composition root.

**Tech Stack:** Rust 1.99 (edition 2024), `tracing`, `tracing-subscriber`, `tracing-appender`,
`serde_json`, `time`, `uuid`, `thiserror`, `anyhow`, `clap`, `dirs`, OpenTelemetry
(`opentelemetry`, `opentelemetry_sdk`, `opentelemetry-otlp`, `tracing-opentelemetry`,
`opentelemetry-appender-tracing`), `cargo-deny`, GitHub Actions, mise.

**Spec:** `docs/superpowers/specs/2026-10-15-rust-architecture-overview-design.md`
(sections 1, 2, 3, 3.1–3.3, 8, 9, 10). Read sections 1–3 before starting.

## Global Constraints

- Rust toolchain `1.99.0` (pinned in `mise.toml` and `rust-toolchain.toml`), edition `2024`.
- Workspace lives at the repo root; `rust/audiofx` stays **outside** the workspace (excluded) so
  its maturin and wasm-pack builds keep working until sub-project 2 moves it.
- Crate directories and allowed dependencies exactly as spec section 1:
  `domain` → nothing of ours; `dsp` → nothing of ours; `mir` → `dsp`;
  `application` → `domain`, `dsp`, `mir`; `adapters/*` → `application`, `domain`, `dsp`, `mir`;
  `ui-kit` → nothing of ours; `apps/*` → everything; `plugins/*` → `dsp`, `ui-kit`.
- `domain`, `dsp`, `mir`, `ui-kit` do not log and do not use serde.
- No `unwrap`/`expect`/`panic!` outside tests (clippy, denied). Library crates use `thiserror`;
  only `apps/*` use `anyhow`.
- Ports are injected through constructors; no global state outside composition roots.
- Licence rule: core and plugins MIT; no GPL crates (`cargo-deny` enforces).
- Log file format: JSON Lines, one object per event, field names from spec section 3.2,
  `log.schema_version = 1`.
- Log defaults: enabled, level `info`, rotation daily, keep 7 files; location Linux
  `~/.local/state/infamous-audio/logs`, macOS `~/Library/Logs/infamous-audio`.
- OTLP export off by default; default endpoint `http://localhost:4318`; no data leaves the machine
  unless configured.
- Platforms: Linux and macOS; CI must pass on both.
- Commit messages: Conventional Commits (commitizen hook). Never commit to `main` (hook); work on
  a feature branch, e.g. `feat/rust-workspace-foundation`.

## Review Focus

1. **Log directory missing or not writable** → the program keeps running, logs go to stderr, and
   the logging status reports `Degraded` with the reason. Test: Task 7, step 1, test
   `unwritable_directory_degrades_to_stderr`.
2. **Malformed or half-written log lines** (crash mid-write, manual edits) → `QueryLogs` skips
   them, counts them in `skipped_lines`, and still returns the valid records. Test: Task 8,
   step 1, test `skips_and_counts_malformed_lines`.
3. **Invalid `SetLogSettings`** (relative directory, retention 0, bad module name) → rejected
   with `AppError::InvalidSettings`, and the previously active settings stay active. Test:
   Task 5, step 1, test `invalid_settings_are_rejected_and_not_applied`.
4. **Very large log directories** → `QueryLogs` memory stays bounded by `limit`; the newest
   matches win and `truncated` is set. Test: Task 8, step 1, test
   `limit_keeps_newest_and_reports_truncation`.
5. **OTLP enabled but collector unreachable** → commands are not blocked and shutdown finishes
   within 10 seconds. Test: Task 9, step 1, test `unreachable_collector_does_not_block_shutdown`.

---

## File Structure

```
Cargo.toml                                  workspace, shared deps, lints        (Task 1, extended)
rust-toolchain.toml                         toolchain pin                         (Task 1)
clippy.toml                                 test exemptions for clippy            (Task 1)
.cargo/config.toml                          `cargo xtask` alias                   (Task 2)
deny.toml                                   licence/advisory/source policy        (Task 3)
crates/domain/{Cargo.toml,src/lib.rs}       skeleton                              (Task 1)
crates/dsp/{Cargo.toml,src/lib.rs}          skeleton                              (Task 1)
crates/mir/{Cargo.toml,src/lib.rs}          skeleton (depends on dsp)             (Task 1)
crates/application/
  Cargo.toml                                                                     (Task 4)
  src/lib.rs                                module wiring                         (Task 4, 5, 6)
  src/diagnostics.rs                        LogLevel, LogSettings, LogQuery, LogRecord (Task 4)
  src/command.rs                            CommandId, Command                    (Task 4)
  src/event.rs                              Event                                 (Task 4)
  src/error.rs                              AppError                              (Task 4)
  src/ports.rs                              LogControl, LogStore, Metrics, Clock  (Task 4)
  src/fakes.rs                              in-memory port fakes (feature `fakes`) (Task 4)
  src/pipeline.rs                           CommandHandler, Middleware, Next, Pipeline (Task 5)
  src/app.rs                                Application::execute                  (Task 5)
  src/diagnostics_handler.rs                DiagnosticsHandler                    (Task 5)
  src/middleware.rs                         TracingMiddleware, MetricsMiddleware  (Task 6)
crates/adapters/logging/
  Cargo.toml                                                                     (Task 7)
  src/lib.rs                                build(), LoggingConfig, LoggingRuntime (Task 7, 9)
  src/filter.rs                             settings → EnvFilter directives       (Task 7)
  src/writer.rs                             SwitchableWriter, file rotation       (Task 7)
  src/json_layer.rs                         JSON Lines layer (schema 3.2)         (Task 7)
  src/store.rs                              FileLogStore (QueryLogs)              (Task 8)
  src/telemetry.rs                          OTLP providers, TelemetrySettings     (Task 9)
  src/metrics.rs                            OtelMetrics (Metrics port)            (Task 9)
  tests/roundtrip.rs                        write via layer, read via store       (Task 8)
apps/cli/
  Cargo.toml                                                                     (Task 10)
  src/main.rs                               composition root + clap commands      (Task 10)
  src/render.rs                             human/JSON output of records          (Task 10)
  tests/cli.rs                              end-to-end tests                       (Task 10)
xtask/{Cargo.toml,src/main.rs,src/arch.rs}  arch-check                            (Task 2)
dev/observability/compose.yaml              local Grafana LGTM stack              (Task 11)
.github/workflows/ci.yml                    rust + rust-deny jobs                 (Task 11)
.pre-commit-config.yaml                     cargo fmt, arch-check, clippy hooks   (Task 11)
mise.toml                                   rust tasks, cargo-deny tool           (Task 3, 11)
pyproject.toml                              commitizen bumps Cargo.toml           (Task 11)
ARCHITECTURE.md                             Rust workspace section                (Task 11)
.gitignore                                  /target/                              (Task 1)
```

---

### Task 1: Workspace scaffold with lint policy and skeleton inner crates

**Files:**
- Create: `Cargo.toml`, `rust-toolchain.toml`, `clippy.toml`
- Create: `crates/domain/Cargo.toml`, `crates/domain/src/lib.rs`
- Create: `crates/dsp/Cargo.toml`, `crates/dsp/src/lib.rs`
- Create: `crates/mir/Cargo.toml`, `crates/mir/src/lib.rs`
- Modify: `.gitignore`

**Interfaces:**
- Consumes: nothing.
- Produces: workspace with members `crates/domain` (`infamous-domain`), `crates/dsp`
  (`infamous-dsp`), `crates/mir` (`infamous-mir`); `[workspace.dependencies]` entries
  `infamous-domain`, `infamous-dsp`, `infamous-mir` as path deps; `[workspace.lints]` used by
  every crate via `[lints] workspace = true`.

- [ ] **Step 1: Create the branch**

```bash
git switch main && git pull && git switch -c feat/rust-workspace-foundation
```

- [ ] **Step 2: Write `Cargo.toml` at the repo root**

```toml
[workspace]
resolver = "3"
members = [
    "crates/domain",
    "crates/dsp",
    "crates/mir",
]
# The audiofx crate keeps its own maturin/wasm-pack builds until sub-project 2 splits it.
exclude = ["rust/audiofx"]

[workspace.package]
version = "0.11.0"
edition = "2024"
rust-version = "1.99"
license = "MIT"
repository = "https://github.com/Hai-Fai-Solutions/infamous-audio-skills"
publish = false

[workspace.dependencies]
infamous-domain = { path = "crates/domain" }
infamous-dsp = { path = "crates/dsp" }
infamous-mir = { path = "crates/mir" }

[workspace.lints.rust]
unsafe_code = "forbid"
missing_docs = "warn"

[workspace.lints.clippy]
all = { level = "deny", priority = -1 }
unwrap_used = "deny"
expect_used = "deny"
panic = "deny"
todo = "deny"
dbg_macro = "deny"
print_stdout = "deny"
```

- [ ] **Step 3: Write `rust-toolchain.toml` and `clippy.toml`**

`rust-toolchain.toml`:

```toml
[toolchain]
channel = "1.99.0"
components = ["clippy", "rustfmt"]
```

`clippy.toml`:

```toml
# Tests may unwrap, expect and panic; production code may not (see workspace lints).
allow-unwrap-in-tests = true
allow-expect-in-tests = true
allow-panic-in-tests = true
```

- [ ] **Step 4: Create the three skeleton crates**

`crates/domain/Cargo.toml`:

```toml
[package]
name = "infamous-domain"
description = "Pure domain model: projects, stems, regions, tempo maps. No I/O, no threads, no serde."
version.workspace = true
edition.workspace = true
rust-version.workspace = true
license.workspace = true
publish.workspace = true

[lints]
workspace = true
```

`crates/domain/src/lib.rs`:

```rust
//! Pure domain model of infamous-audio: projects, stems, regions and tempo maps.
//!
//! Rules (architecture spec, section 1): no I/O, no threads, no serialization, no logging.
//! Errors are returned as values. Types arrive with the sub-projects that need them.
```

`crates/dsp/Cargo.toml`:

```toml
[package]
name = "infamous-dsp"
description = "Realtime-safe DSP algorithms shared by the engine and the plugins."
version.workspace = true
edition.workspace = true
rust-version.workspace = true
license.workspace = true
publish.workspace = true

[lints]
workspace = true
```

`crates/dsp/src/lib.rs`:

```rust
//! Realtime-safe DSP algorithms shared by the audio engine and the CLAP plugins.
//!
//! Rules (architecture spec, section 1): no allocation inside `process()`, no I/O, no logging,
//! no dependency on any other crate of this workspace.
```

`crates/mir/Cargo.toml`:

```toml
[package]
name = "infamous-mir"
description = "Music information retrieval: onsets, beat tracking, pitch, drum classification."
version.workspace = true
edition.workspace = true
rust-version.workspace = true
license.workspace = true
publish.workspace = true

[dependencies]
infamous-dsp.workspace = true

[lints]
workspace = true
```

`crates/mir/src/lib.rs`:

```rust
//! Music information retrieval algorithms: onsets, beat tracking, pitch tracking and drum
//! classification. Pure computation on top of `infamous-dsp`; no I/O, no logging.
```

- [ ] **Step 5: Ignore the workspace build directory**

Append to `.gitignore`, directly below the existing `rust/*/target/` line:

```
/target/
```

- [ ] **Step 6: Verify the workspace builds cleanly**

Run: `cargo build --workspace && cargo clippy --workspace --all-targets -- -D warnings && cargo fmt --all --check`
Expected: all three succeed with no warnings. `Cargo.lock` is created at the repo root.

- [ ] **Step 7: Verify the audiofx crate is unaffected**

Run: `cargo test --manifest-path rust/audiofx/Cargo.toml`
Expected: PASS (same result as on `main`).

- [ ] **Step 8: Commit**

```bash
git add Cargo.toml Cargo.lock rust-toolchain.toml clippy.toml .gitignore crates/
git commit -m "build(rust): add workspace scaffold with lint policy and inner skeleton crates"
```

---

### Task 2: `cargo xtask arch-check` enforces the layer rules

**Files:**
- Create: `xtask/Cargo.toml`, `xtask/src/main.rs`, `xtask/src/arch.rs`
- Create: `.cargo/config.toml`
- Modify: `Cargo.toml` (add member `xtask`, workspace dependency `serde_json`)

**Interfaces:**
- Consumes: workspace from Task 1.
- Produces: command `cargo xtask arch-check` (exit 0 = ok, 1 = violations, 2 = tool error);
  `arch::Layer::of(&Path) -> Option<Layer>`, `Layer::may_depend_on(self, Layer) -> bool`,
  `arch::parse_metadata(&[u8]) -> Result<Workspace, String>`,
  `arch::check(&Workspace) -> Vec<Violation>`.

- [ ] **Step 1: Register the crate and the alias**

In `Cargo.toml`, add `"xtask"` to `members` and add to `[workspace.dependencies]`:

```toml
serde_json = "1"
```

`.cargo/config.toml`:

```toml
[alias]
xtask = "run --quiet --package xtask --"
```

`xtask/Cargo.toml`:

```toml
[package]
name = "xtask"
description = "Workspace automation (architecture rules)."
version.workspace = true
edition.workspace = true
rust-version.workspace = true
license.workspace = true
publish.workspace = true

[dependencies]
serde_json.workspace = true

[lints]
workspace = true
```

- [ ] **Step 2: Write the failing tests in `xtask/src/arch.rs`**

Create `xtask/src/arch.rs` with only the test module first, so the build fails on missing items:

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn krate(name: &str, dir: &str, deps: &[&str]) -> Crate {
        Crate {
            name: name.to_owned(),
            dir: PathBuf::from(dir),
            path_deps: deps.iter().map(|d| (*d).to_owned()).collect(),
        }
    }

    #[test]
    fn classifies_crates_by_directory() {
        assert_eq!(Layer::of(Path::new("crates/domain")), Some(Layer::Domain));
        assert_eq!(Layer::of(Path::new("crates/adapters/logging")), Some(Layer::Adapter));
        assert_eq!(Layer::of(Path::new("apps/cli")), Some(Layer::App));
        assert_eq!(Layer::of(Path::new("plugins/compressor")), Some(Layer::Plugin));
        assert_eq!(Layer::of(Path::new("xtask")), Some(Layer::Tool));
        assert_eq!(Layer::of(Path::new("misc/thing")), None);
    }

    #[test]
    fn allowed_edges_produce_no_violations() {
        let ws = Workspace {
            crates: vec![
                krate("infamous-domain", "crates/domain", &[]),
                krate("infamous-dsp", "crates/dsp", &[]),
                krate("infamous-mir", "crates/mir", &["infamous-dsp"]),
                krate("infamous-application", "crates/application", &["infamous-domain", "infamous-mir"]),
                krate("infamous-adapter-logging", "crates/adapters/logging", &["infamous-application"]),
                krate("infamous-cli", "apps/cli", &["infamous-application", "infamous-adapter-logging"]),
            ],
        };
        assert_eq!(check(&ws), vec![]);
    }

    #[test]
    fn inner_layer_depending_outward_is_a_violation() {
        let ws = Workspace {
            crates: vec![
                krate("infamous-domain", "crates/domain", &["infamous-application"]),
                krate("infamous-application", "crates/application", &[]),
            ],
        };
        assert_eq!(
            check(&ws),
            vec![Violation::ForbiddenEdge {
                from: "infamous-domain".to_owned(),
                from_layer: Layer::Domain,
                to: "infamous-application".to_owned(),
                to_layer: Layer::Application,
            }]
        );
    }

    #[test]
    fn adapter_depending_on_adapter_is_a_violation() {
        let ws = Workspace {
            crates: vec![
                krate("infamous-adapter-a", "crates/adapters/a", &["infamous-adapter-b"]),
                krate("infamous-adapter-b", "crates/adapters/b", &[]),
            ],
        };
        assert_eq!(check(&ws).len(), 1);
    }

    #[test]
    fn plugin_depending_on_application_is_a_violation() {
        let ws = Workspace {
            crates: vec![
                krate("infamous-plugin-x", "plugins/x", &["infamous-application"]),
                krate("infamous-application", "crates/application", &[]),
            ],
        };
        assert_eq!(check(&ws).len(), 1);
    }

    #[test]
    fn unclassified_crate_is_a_violation() {
        let ws = Workspace { crates: vec![krate("stray", "misc/stray", &[])] };
        assert_eq!(
            check(&ws),
            vec![Violation::Unclassified { krate: "stray".to_owned(), dir: PathBuf::from("misc/stray") }]
        );
    }

    #[test]
    fn path_dependency_outside_the_workspace_is_a_violation() {
        let ws = Workspace { crates: vec![krate("infamous-dsp", "crates/dsp", &["audiofx"])] };
        assert_eq!(
            check(&ws),
            vec![Violation::UnknownPathDependency { krate: "infamous-dsp".to_owned(), dependency: "audiofx".to_owned() }]
        );
    }

    #[test]
    fn parses_cargo_metadata_keeping_only_path_dependencies() {
        let json = br#"{
            "workspace_root": "/repo",
            "packages": [{
                "name": "infamous-mir",
                "manifest_path": "/repo/crates/mir/Cargo.toml",
                "dependencies": [
                    {"name": "infamous-dsp", "path": "/repo/crates/dsp", "kind": null},
                    {"name": "serde_json", "kind": null}
                ]
            }]
        }"#;
        let ws = parse_metadata(json).unwrap();
        assert_eq!(ws.crates.len(), 1);
        assert_eq!(ws.crates[0].dir, PathBuf::from("crates/mir"));
        assert_eq!(ws.crates[0].path_deps, vec!["infamous-dsp".to_owned()]);
    }
}
```

- [ ] **Step 3: Run the tests to verify they fail**

Run: `cargo test -p xtask`
Expected: FAIL to compile (`Crate`, `Layer`, `Workspace`, `check`, … not found). If cargo first
complains that `src/main.rs` is missing, create it with `mod arch; fn main() {}` and re-run.

- [ ] **Step 4: Implement `arch.rs` above the test module**

```rust
//! Layer rules for the Rust workspace (architecture spec, section 1).
//!
//! Cargo only prevents dependency cycles; these rules also forbid edges that point outward.

use std::collections::HashMap;
use std::fmt;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Architectural layer of a crate, derived from its directory.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Layer {
    /// `crates/domain`
    Domain,
    /// `crates/dsp`
    Dsp,
    /// `crates/mir`
    Mir,
    /// `crates/application`
    Application,
    /// `crates/adapters/*`
    Adapter,
    /// `crates/ui-kit`
    UiKit,
    /// `apps/*` (composition roots)
    App,
    /// `plugins/*`
    Plugin,
    /// `xtask`
    Tool,
}

impl Layer {
    /// Classifies a crate by its directory relative to the workspace root.
    pub fn of(relative_dir: &Path) -> Option<Self> {
        let parts: Vec<&str> = relative_dir.iter().filter_map(|p| p.to_str()).collect();
        match parts.as_slice() {
            ["crates", "domain"] => Some(Self::Domain),
            ["crates", "dsp"] => Some(Self::Dsp),
            ["crates", "mir"] => Some(Self::Mir),
            ["crates", "application"] => Some(Self::Application),
            ["crates", "adapters", _] => Some(Self::Adapter),
            ["crates", "ui-kit"] => Some(Self::UiKit),
            ["apps", _] => Some(Self::App),
            ["plugins", _] => Some(Self::Plugin),
            ["xtask"] => Some(Self::Tool),
            _ => None,
        }
    }

    /// Whether a crate in this layer may depend on a crate in `target`.
    pub fn may_depend_on(self, target: Self) -> bool {
        match self {
            Self::Domain | Self::Dsp | Self::UiKit | Self::Tool => false,
            Self::Mir => target == Self::Dsp,
            Self::Application => matches!(target, Self::Domain | Self::Dsp | Self::Mir),
            Self::Adapter => {
                matches!(target, Self::Application | Self::Domain | Self::Dsp | Self::Mir)
            }
            Self::App => target != Self::Tool,
            Self::Plugin => matches!(target, Self::Dsp | Self::UiKit),
        }
    }
}

/// One workspace crate with its path dependencies (by package name).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Crate {
    /// Package name.
    pub name: String,
    /// Directory relative to the workspace root.
    pub dir: PathBuf,
    /// Names of dependencies that are referenced by path.
    pub path_deps: Vec<String>,
}

/// The crates of the workspace.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Workspace {
    /// All workspace member crates.
    pub crates: Vec<Crate>,
}

/// A broken layer rule.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Violation {
    /// The crate's directory maps to no layer.
    Unclassified {
        /// Package name.
        krate: String,
        /// Directory relative to the workspace root.
        dir: PathBuf,
    },
    /// A dependency edge the layer table does not allow.
    ForbiddenEdge {
        /// Depending crate.
        from: String,
        /// Its layer.
        from_layer: Layer,
        /// Dependency.
        to: String,
        /// Its layer.
        to_layer: Layer,
    },
    /// A path dependency on a crate that is not a workspace member.
    UnknownPathDependency {
        /// Depending crate.
        krate: String,
        /// The unknown dependency.
        dependency: String,
    },
}

impl fmt::Display for Violation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unclassified { krate, dir } => write!(
                f,
                "{krate} ({}) is in no known layer directory (crates/*, crates/adapters/*, apps/*, plugins/*)",
                dir.display()
            ),
            Self::ForbiddenEdge { from, from_layer, to, to_layer } => {
                write!(f, "{from} ({from_layer:?}) must not depend on {to} ({to_layer:?})")
            }
            Self::UnknownPathDependency { krate, dependency } => {
                write!(f, "{krate} has a path dependency on {dependency}, which is not a workspace member")
            }
        }
    }
}

/// Checks every crate's path dependencies against the layer table.
pub fn check(workspace: &Workspace) -> Vec<Violation> {
    let layers: HashMap<&str, Option<Layer>> = workspace
        .crates
        .iter()
        .map(|c| (c.name.as_str(), Layer::of(&c.dir)))
        .collect();
    let mut violations = Vec::new();
    for krate in &workspace.crates {
        let Some(from_layer) = Layer::of(&krate.dir) else {
            violations.push(Violation::Unclassified { krate: krate.name.clone(), dir: krate.dir.clone() });
            continue;
        };
        for dep in &krate.path_deps {
            match layers.get(dep.as_str()) {
                None => violations.push(Violation::UnknownPathDependency {
                    krate: krate.name.clone(),
                    dependency: dep.clone(),
                }),
                // The dependency itself is reported as unclassified.
                Some(None) => {}
                Some(Some(to_layer)) if !from_layer.may_depend_on(*to_layer) => {
                    violations.push(Violation::ForbiddenEdge {
                        from: krate.name.clone(),
                        from_layer,
                        to: dep.clone(),
                        to_layer: *to_layer,
                    });
                }
                Some(Some(_)) => {}
            }
        }
    }
    violations
}

/// Runs `cargo metadata` for the current workspace and parses it.
pub fn load_workspace() -> Result<Workspace, String> {
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".to_owned());
    let output = Command::new(cargo)
        .args(["metadata", "--format-version", "1", "--no-deps"])
        .output()
        .map_err(|e| format!("cannot run cargo metadata: {e}"))?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).into_owned());
    }
    parse_metadata(&output.stdout)
}

/// Parses `cargo metadata --format-version 1 --no-deps` output.
pub fn parse_metadata(json: &[u8]) -> Result<Workspace, String> {
    let value: serde_json::Value =
        serde_json::from_slice(json).map_err(|e| format!("invalid cargo metadata: {e}"))?;
    let root = PathBuf::from(value["workspace_root"].as_str().ok_or("missing workspace_root")?);
    let packages = value["packages"].as_array().ok_or("missing packages")?;
    let mut crates = Vec::with_capacity(packages.len());
    for package in packages {
        let name = package["name"].as_str().ok_or("package without name")?.to_owned();
        let manifest = PathBuf::from(package["manifest_path"].as_str().ok_or("package without manifest_path")?);
        let dir = manifest
            .parent()
            .and_then(|d| d.strip_prefix(&root).ok())
            .map(Path::to_path_buf)
            .ok_or_else(|| format!("{name}: manifest outside the workspace root"))?;
        let path_deps = package["dependencies"]
            .as_array()
            .map(|deps| {
                deps.iter()
                    .filter(|d| d.get("path").is_some())
                    .filter_map(|d| d["name"].as_str().map(str::to_owned))
                    .collect()
            })
            .unwrap_or_default();
        crates.push(Crate { name, dir, path_deps });
    }
    Ok(Workspace { crates })
}
```

`xtask/src/main.rs`:

```rust
//! Workspace automation. Run with `cargo xtask <command>`.

// A command line tool reports to the terminal.
#![allow(clippy::print_stdout)]

mod arch;

use std::process::ExitCode;

fn main() -> ExitCode {
    let command = std::env::args().nth(1);
    match command.as_deref() {
        Some("arch-check") => run_arch_check(),
        _ => {
            eprintln!("usage: cargo xtask arch-check");
            ExitCode::from(2)
        }
    }
}

fn run_arch_check() -> ExitCode {
    match arch::load_workspace().map(|ws| arch::check(&ws)) {
        Ok(violations) if violations.is_empty() => {
            println!("arch-check: ok");
            ExitCode::SUCCESS
        }
        Ok(violations) => {
            for violation in &violations {
                eprintln!("arch-check: {violation}");
            }
            ExitCode::FAILURE
        }
        Err(error) => {
            eprintln!("arch-check: {error}");
            ExitCode::from(2)
        }
    }
}
```

- [ ] **Step 5: Run the tests to verify they pass**

Run: `cargo test -p xtask`
Expected: PASS (8 tests).

- [ ] **Step 6: Run the check against the real workspace**

Run: `cargo xtask arch-check`
Expected: `arch-check: ok`, exit code 0.

- [ ] **Step 7: Prove it catches a real violation, then revert**

Add `infamous-mir.workspace = true` under a new `[dependencies]` section in
`crates/dsp/Cargo.toml`, run `cargo xtask arch-check`.
Expected: exit code 1 and `arch-check: infamous-dsp (Dsp) must not depend on infamous-mir (Mir)`.
Cargo may instead report a dependency cycle (dsp ↔ mir); either failure is acceptable. Revert the
change with `git checkout crates/dsp/Cargo.toml` and re-run: `arch-check: ok`.

- [ ] **Step 8: Lint and commit**

Run: `cargo clippy --workspace --all-targets -- -D warnings && cargo fmt --all --check`
Expected: clean.

```bash
git add Cargo.toml Cargo.lock .cargo/config.toml xtask/
git commit -m "build(rust): add cargo xtask arch-check enforcing the layer rules"
```

---

### Task 3: Licence, advisory and source policy with cargo-deny

**Files:**
- Create: `deny.toml`
- Modify: `mise.toml` (`[tools]`: add cargo-deny)

**Interfaces:**
- Consumes: workspace from Tasks 1–2.
- Produces: `cargo deny check` passing; policy reused by CI in Task 11.

- [ ] **Step 1: Install the tool through mise**

Add to `[tools]` in `mise.toml`:

```toml
"cargo:cargo-deny" = "latest"
```

Run: `mise install && cargo deny --version`
Expected: prints a version.

- [ ] **Step 2: Write `deny.toml`**

```toml
# Dependency policy for the Rust workspace (architecture spec D11 and section 10).
# The core and our plugins stay MIT: GPL licences are not on the allow list.
# Advisories come from the RustSec database (the same source cargo-audit uses).

[graph]
all-features = true

[advisories]
yanked = "deny"

[licenses]
allow = [
    "MIT",
    "Apache-2.0",
    "Apache-2.0 WITH LLVM-exception",
    "BSD-2-Clause",
    "BSD-3-Clause",
    "ISC",
    "Unicode-3.0",
    "Zlib",
    "CC0-1.0",
]
confidence-threshold = 0.93

[licenses.private]
# Workspace crates are `publish = false`; their licence is the repo's MIT licence.
ignore = true

[bans]
multiple-versions = "warn"
wildcards = "deny"
allow-wildcard-paths = true

[sources]
unknown-registry = "deny"
unknown-git = "deny"
```

- [ ] **Step 3: Run the policy**

Run: `cargo deny check`
Expected: `advisories ok, bans ok, licenses ok, sources ok`. If cargo-deny rejects a key as
unknown, run `cargo deny init` into a scratch file, compare key names for the installed version,
and adjust only the key names; the policy (which licences, deny GPL) stays the same.

- [ ] **Step 4: Prove GPL is rejected, then revert**

Temporarily add `license = "GPL-3.0-only"` to `crates/dsp/Cargo.toml`'s `[package]` (replacing
`license.workspace = true`) and set `[licenses.private] ignore = false` in `deny.toml`. Run
`cargo deny check licenses`.
Expected: FAIL naming `GPL-3.0-only` as not allowed. Revert both files
(`git checkout crates/dsp/Cargo.toml deny.toml`), re-run: `licenses ok`.

- [ ] **Step 5: Commit**

```bash
git add deny.toml mise.toml
git commit -m "build(rust): add cargo-deny licence, advisory and source policy"
```

---

### Task 4: Application vocabulary — diagnostics types, commands, events, errors, ports, fakes

**Files:**
- Create: `crates/application/Cargo.toml`
- Create: `crates/application/src/lib.rs`, `src/diagnostics.rs`, `src/command.rs`,
  `src/event.rs`, `src/error.rs`, `src/ports.rs`, `src/fakes.rs`
- Modify: `Cargo.toml` (member, workspace deps `thiserror`, `tracing`, `infamous-application`)

**Interfaces:**
- Consumes: `infamous-domain`, `infamous-dsp`, `infamous-mir` (declared, unused for now).
- Produces (all re-exported from `infamous_application`):
  - `LogLevel { Trace, Debug, Info, Warn, Error }` with `as_str(self) -> &'static str`,
    `parse(&str) -> Option<LogLevel>`, `Display` (lowercase), ordering Trace < … < Error.
  - `LogSettings { enabled: bool, level: LogLevel, module_levels: BTreeMap<String, LogLevel>, directory: PathBuf, retention_days: u32 }`,
    `LogSettings::with_directory(PathBuf) -> LogSettings`, `validate(&self) -> Result<(), SettingsError>`,
    `LogSettings::DEFAULT_RETENTION_DAYS = 7`, `MAX_RETENTION_DAYS = 365`.
  - `LogQuery { since_unix_ms: Option<i64>, min_level: Option<LogLevel>, target_prefix: Option<String>, text: Option<String>, command_id: Option<u64>, limit: usize }`,
    `LogQuery::recent() -> LogQuery`, `validate(&self) -> Result<(), QueryError>`,
    `matches(&self, &LogRecord) -> bool`, `DEFAULT_LIMIT = 100`, `MAX_LIMIT = 10_000`.
  - `LogRecord { timestamp_unix_ms: i64, level: LogLevel, target: String, message: String, command_id: Option<u64>, fields: BTreeMap<String, String> }`.
  - `LogQueryResult { records: Vec<LogRecord>, skipped_lines: usize, truncated: bool }`.
  - `SettingsError`, `QueryError` (thiserror).
  - `CommandId(pub u64)`; `Command { GetLogSettings, SetLogSettings(LogSettings), QueryLogs(LogQuery) }`,
    `Command::kind(&self) -> &'static str`.
  - `Event { LogSettingsReported(LogSettings), LogSettingsChanged(LogSettings), LogsQueried(LogQueryResult) }`.
  - `AppError { InvalidSettings(SettingsError), InvalidQuery(QueryError), Port { port: &'static str, message: String } }`.
  - Ports: `LogControl { fn current(&self) -> LogSettings; fn apply(&self, &LogSettings) -> Result<(), PortError>; }`,
    `LogStore { fn query(&self, directory: &Path, query: &LogQuery) -> Result<LogQueryResult, PortError>; }`,
    `Metrics { fn record_command(&self, kind: &'static str, outcome: Outcome, duration: Duration); }`,
    `Clock { fn now(&self) -> Instant; }`, `Outcome { Ok, Error }` with `as_str`, `PortError(pub String)`.
  - Feature `fakes`: `FakeLogControl`, `FakeLogStore`, `RecordingMetrics`, `FakeClock` (all `Clone`,
    shared state via `Rc<RefCell<…>>`).

- [ ] **Step 1: Create the crate manifest and register it**

Add `"crates/application"` to `members` in `Cargo.toml` and to `[workspace.dependencies]`:

```toml
infamous-application = { path = "crates/application" }
thiserror = "2"
tracing = "0.1"
```

`crates/application/Cargo.toml`:

```toml
[package]
name = "infamous-application"
description = "Use cases, command layer, middleware and ports."
version.workspace = true
edition.workspace = true
rust-version.workspace = true
license.workspace = true
publish.workspace = true

[features]
# In-memory port fakes for tests in this crate and in composition roots.
fakes = []

[dependencies]
infamous-domain.workspace = true
infamous-dsp.workspace = true
infamous-mir.workspace = true
thiserror.workspace = true
tracing.workspace = true

[lints]
workspace = true
```

- [ ] **Step 2: Write the failing tests for the diagnostics vocabulary**

`crates/application/src/diagnostics.rs` (tests only for now):

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn settings() -> LogSettings {
        LogSettings::with_directory(PathBuf::from("/tmp/logs"))
    }

    fn record(level: LogLevel, target: &str, message: &str, command_id: Option<u64>, ts: i64) -> LogRecord {
        LogRecord {
            timestamp_unix_ms: ts,
            level,
            target: target.to_owned(),
            message: message.to_owned(),
            command_id,
            fields: BTreeMap::new(),
        }
    }

    #[test]
    fn defaults_match_the_spec() {
        let s = settings();
        assert!(s.enabled);
        assert_eq!(s.level, LogLevel::Info);
        assert!(s.module_levels.is_empty());
        assert_eq!(s.retention_days, 7);
        assert_eq!(s.validate(), Ok(()));
    }

    #[test]
    fn relative_directory_is_rejected() {
        let s = LogSettings::with_directory(PathBuf::from("logs"));
        assert_eq!(s.validate(), Err(SettingsError::DirectoryNotAbsolute(PathBuf::from("logs"))));
    }

    #[test]
    fn retention_must_be_between_1_and_365() {
        for days in [0, 366] {
            let s = LogSettings { retention_days: days, ..settings() };
            assert_eq!(s.validate(), Err(SettingsError::RetentionOutOfRange(days)));
        }
        assert_eq!(LogSettings { retention_days: 365, ..settings() }.validate(), Ok(()));
    }

    #[test]
    fn module_names_must_be_filter_safe() {
        for bad in ["", "Engine", "engine=debug", "a b", "x,y"] {
            let mut s = settings();
            s.module_levels.insert(bad.to_owned(), LogLevel::Debug);
            assert_eq!(s.validate(), Err(SettingsError::InvalidModule(bad.to_owned())), "{bad:?}");
        }
        let mut s = settings();
        s.module_levels.insert("infamous_application::middleware".to_owned(), LogLevel::Debug);
        assert_eq!(s.validate(), Ok(()));
    }

    #[test]
    fn levels_order_from_trace_to_error_and_round_trip_as_text() {
        assert!(LogLevel::Trace < LogLevel::Debug && LogLevel::Warn < LogLevel::Error);
        for level in [LogLevel::Trace, LogLevel::Debug, LogLevel::Info, LogLevel::Warn, LogLevel::Error] {
            assert_eq!(LogLevel::parse(level.as_str()), Some(level));
            assert_eq!(level.to_string(), level.as_str());
        }
        assert_eq!(LogLevel::parse("INFO"), Some(LogLevel::Info));
        assert_eq!(LogLevel::parse("loud"), None);
    }

    #[test]
    fn query_limit_must_be_between_1_and_max() {
        assert_eq!(LogQuery::recent().validate(), Ok(()));
        for limit in [0, LogQuery::MAX_LIMIT + 1] {
            let q = LogQuery { limit, ..LogQuery::recent() };
            assert_eq!(q.validate(), Err(QueryError::LimitOutOfRange(limit)));
        }
    }

    #[test]
    fn query_matches_combine_all_filters() {
        let r = record(LogLevel::Warn, "infamous_application::middleware", "command failed", Some(7), 1_000);
        assert!(LogQuery::recent().matches(&r));
        assert!(LogQuery { min_level: Some(LogLevel::Warn), ..LogQuery::recent() }.matches(&r));
        assert!(!LogQuery { min_level: Some(LogLevel::Error), ..LogQuery::recent() }.matches(&r));
        assert!(LogQuery { target_prefix: Some("infamous_application".into()), ..LogQuery::recent() }.matches(&r));
        assert!(!LogQuery { target_prefix: Some("infamous_adapter".into()), ..LogQuery::recent() }.matches(&r));
        assert!(LogQuery { text: Some("failed".into()), ..LogQuery::recent() }.matches(&r));
        assert!(!LogQuery { text: Some("ok".into()), ..LogQuery::recent() }.matches(&r));
        assert!(LogQuery { command_id: Some(7), ..LogQuery::recent() }.matches(&r));
        assert!(!LogQuery { command_id: Some(8), ..LogQuery::recent() }.matches(&r));
        assert!(LogQuery { since_unix_ms: Some(1_000), ..LogQuery::recent() }.matches(&r));
        assert!(!LogQuery { since_unix_ms: Some(1_001), ..LogQuery::recent() }.matches(&r));
    }
}
```

`crates/application/src/lib.rs` (temporary, grows in later steps):

```rust
//! Application layer: use cases, the command layer, middleware and ports.
//!
//! Everything a user (or later the MCP interface) does enters through
//! [`Application::execute`](crate::Application) as a [`Command`]. See the architecture spec,
//! sections 2 and 3.

mod diagnostics;
```

- [ ] **Step 3: Run the tests to verify they fail**

Run: `cargo test -p infamous-application`
Expected: FAIL to compile (`LogSettings`, `LogLevel`, … not found).

- [ ] **Step 4: Implement `diagnostics.rs` above the tests**

```rust
//! Diagnostics vocabulary: log levels, log settings and log queries (spec section 3).

use std::collections::BTreeMap;
use std::fmt;
use std::path::PathBuf;

/// Severity of a log event, ordered from least to most severe.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum LogLevel {
    /// Very detailed tracing.
    Trace,
    /// Debugging detail.
    Debug,
    /// Normal operation.
    Info,
    /// Something unexpected that the program handled.
    Warn,
    /// A failure.
    Error,
}

impl LogLevel {
    /// Lowercase name, as used in settings files and log files.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Trace => "trace",
            Self::Debug => "debug",
            Self::Info => "info",
            Self::Warn => "warn",
            Self::Error => "error",
        }
    }

    /// Parses a level name, ignoring ASCII case.
    pub fn parse(text: &str) -> Option<Self> {
        match text.to_ascii_lowercase().as_str() {
            "trace" => Some(Self::Trace),
            "debug" => Some(Self::Debug),
            "info" => Some(Self::Info),
            "warn" => Some(Self::Warn),
            "error" => Some(Self::Error),
            _ => None,
        }
    }
}

impl fmt::Display for LogLevel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // `pad` honours width and alignment, e.g. `{:<5}` in the CLI output.
        f.pad(self.as_str())
    }
}

/// Logging configuration, changeable at runtime through `SetLogSettings`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogSettings {
    /// When false, nothing is logged.
    pub enabled: bool,
    /// Global minimum level.
    pub level: LogLevel,
    /// Per-module minimum levels; keys are `tracing` target prefixes such as
    /// `infamous_adapter_engine`.
    pub module_levels: BTreeMap<String, LogLevel>,
    /// Absolute directory for the log files.
    pub directory: PathBuf,
    /// Number of daily log files to keep.
    pub retention_days: u32,
}

impl LogSettings {
    /// Daily files kept by default.
    pub const DEFAULT_RETENTION_DAYS: u32 = 7;
    /// Upper bound for `retention_days`.
    pub const MAX_RETENTION_DAYS: u32 = 365;

    /// Default settings writing to `directory`.
    pub fn with_directory(directory: PathBuf) -> Self {
        Self {
            enabled: true,
            level: LogLevel::Info,
            module_levels: BTreeMap::new(),
            directory,
            retention_days: Self::DEFAULT_RETENTION_DAYS,
        }
    }

    /// Checks the settings before they are applied.
    pub fn validate(&self) -> Result<(), SettingsError> {
        if !self.directory.is_absolute() {
            return Err(SettingsError::DirectoryNotAbsolute(self.directory.clone()));
        }
        if !(1..=Self::MAX_RETENTION_DAYS).contains(&self.retention_days) {
            return Err(SettingsError::RetentionOutOfRange(self.retention_days));
        }
        if let Some(bad) = self.module_levels.keys().find(|m| !is_valid_module(m)) {
            return Err(SettingsError::InvalidModule(bad.clone()));
        }
        Ok(())
    }
}

fn is_valid_module(name: &str) -> bool {
    !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == ':')
}

/// Why log settings were rejected.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SettingsError {
    /// The directory is relative.
    #[error("log directory must be an absolute path: {0}")]
    DirectoryNotAbsolute(PathBuf),
    /// Retention outside 1..=365.
    #[error("retention must be between 1 and 365 days, got {0}")]
    RetentionOutOfRange(u32),
    /// A module name that cannot be used as a filter target.
    #[error("invalid module name {0:?}: use lowercase letters, digits, '_' and '::'")]
    InvalidModule(String),
}

/// A filter over stored log records.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogQuery {
    /// Only records at or after this time (Unix milliseconds).
    pub since_unix_ms: Option<i64>,
    /// Only records at or above this level.
    pub min_level: Option<LogLevel>,
    /// Only records whose target starts with this prefix.
    pub target_prefix: Option<String>,
    /// Only records whose message contains this text.
    pub text: Option<String>,
    /// Only records written while this command ran.
    pub command_id: Option<u64>,
    /// Maximum number of records returned; the newest matches win.
    pub limit: usize,
}

impl LogQuery {
    /// Limit used by [`LogQuery::recent`].
    pub const DEFAULT_LIMIT: usize = 100;
    /// Largest allowed limit.
    pub const MAX_LIMIT: usize = 10_000;

    /// The newest [`Self::DEFAULT_LIMIT`] records, unfiltered.
    pub fn recent() -> Self {
        Self {
            since_unix_ms: None,
            min_level: None,
            target_prefix: None,
            text: None,
            command_id: None,
            limit: Self::DEFAULT_LIMIT,
        }
    }

    /// Checks the query before it runs.
    pub fn validate(&self) -> Result<(), QueryError> {
        if !(1..=Self::MAX_LIMIT).contains(&self.limit) {
            return Err(QueryError::LimitOutOfRange(self.limit));
        }
        Ok(())
    }

    /// Whether `record` passes every filter of this query.
    pub fn matches(&self, record: &LogRecord) -> bool {
        self.since_unix_ms.is_none_or(|since| record.timestamp_unix_ms >= since)
            && self.min_level.is_none_or(|level| record.level >= level)
            && self.target_prefix.as_deref().is_none_or(|p| record.target.starts_with(p))
            && self.text.as_deref().is_none_or(|t| record.message.contains(t))
            && self.command_id.is_none_or(|id| record.command_id == Some(id))
    }
}

/// Why a log query was rejected.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum QueryError {
    /// Limit outside 1..=10 000.
    #[error("limit must be between 1 and 10000, got {0}")]
    LimitOutOfRange(usize),
}

/// One stored log event.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogRecord {
    /// Event time (Unix milliseconds).
    pub timestamp_unix_ms: i64,
    /// Severity.
    pub level: LogLevel,
    /// `tracing` target (module path).
    pub target: String,
    /// Human-readable message.
    pub message: String,
    /// Command whose span the event was written in.
    pub command_id: Option<u64>,
    /// All other fields, rendered as text.
    pub fields: BTreeMap<String, String>,
}

/// Result of a log query.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LogQueryResult {
    /// Matching records, oldest first.
    pub records: Vec<LogRecord>,
    /// Lines that could not be parsed.
    pub skipped_lines: usize,
    /// True when more records matched than `limit` allowed.
    pub truncated: bool,
}
```

- [ ] **Step 5: Run the diagnostics tests to verify they pass**

Run: `cargo test -p infamous-application`
Expected: PASS (7 tests).

- [ ] **Step 6: Write commands, events, errors and ports**

`crates/application/src/command.rs`:

```rust
//! Commands: the single way to ask the application to do something (spec section 2).

use crate::diagnostics::{LogQuery, LogSettings};

/// Identifies one command execution; appears in logs as `command.id`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CommandId(pub u64);

/// Every action the application accepts. Later sub-projects add variants.
#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    /// Report the active log settings.
    GetLogSettings,
    /// Validate and apply new log settings at runtime.
    SetLogSettings(LogSettings),
    /// Read stored log records.
    QueryLogs(LogQuery),
}

impl Command {
    /// Stable name used in logs (`command.kind`) and metrics.
    pub fn kind(&self) -> &'static str {
        match self {
            Self::GetLogSettings => "GetLogSettings",
            Self::SetLogSettings(_) => "SetLogSettings",
            Self::QueryLogs(_) => "QueryLogs",
        }
    }
}
```

`crates/application/src/event.rs`:

```rust
//! Events: what happened as a result of a command. The UI updates only from events.

use crate::diagnostics::{LogQueryResult, LogSettings};

/// Outcome notifications emitted by command handlers.
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    /// Answer to `GetLogSettings`.
    LogSettingsReported(LogSettings),
    /// New log settings are active.
    LogSettingsChanged(LogSettings),
    /// Answer to `QueryLogs`.
    LogsQueried(LogQueryResult),
}
```

`crates/application/src/error.rs`:

```rust
//! Errors returned by `Application::execute`. A failed command changes nothing.

use crate::diagnostics::{QueryError, SettingsError};

/// Why a command failed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum AppError {
    /// Log settings failed validation.
    #[error("invalid log settings: {0}")]
    InvalidSettings(#[from] SettingsError),
    /// Log query failed validation.
    #[error("invalid log query: {0}")]
    InvalidQuery(#[from] QueryError),
    /// An adapter behind a port failed.
    #[error("{port} failed: {message}")]
    Port {
        /// Name of the port.
        port: &'static str,
        /// Adapter error message.
        message: String,
    },
}
```

`crates/application/src/ports.rs`:

```rust
//! Ports: what the application needs from the outside world. Adapters implement them;
//! composition roots inject them through constructors.

use std::path::Path;
use std::time::{Duration, Instant};

use crate::diagnostics::{LogQuery, LogQueryResult, LogSettings};

/// Error reported by an adapter.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct PortError(pub String);

/// Reads and changes the active logging configuration.
pub trait LogControl {
    /// Settings currently in effect.
    fn current(&self) -> LogSettings;
    /// Applies validated settings; on error the previous settings stay active.
    fn apply(&self, settings: &LogSettings) -> Result<(), PortError>;
}

/// Reads stored log records.
pub trait LogStore {
    /// Runs `query` over the log files in `directory`.
    fn query(&self, directory: &Path, query: &LogQuery) -> Result<LogQueryResult, PortError>;
}

/// Whether a command succeeded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// Returned `Ok`.
    Ok,
    /// Returned `Err`.
    Error,
}

impl Outcome {
    /// Lowercase name used as a metric attribute.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ok => "ok",
            Self::Error => "error",
        }
    }
}

/// Records application metrics (spec section 3.3).
pub trait Metrics {
    /// One finished command.
    fn record_command(&self, kind: &'static str, outcome: Outcome, duration: Duration);
}

/// Monotonic time source; injected so durations are testable.
pub trait Clock {
    /// Current instant.
    fn now(&self) -> Instant;
}
```

- [ ] **Step 7: Write the fakes**

`crates/application/src/fakes.rs`:

```rust
//! In-memory port fakes for tests (feature `fakes`). Clones share state, so a test can keep
//! one clone for assertions and hand another to the application.

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};

use crate::diagnostics::{LogQuery, LogQueryResult, LogRecord, LogSettings};
use crate::ports::{Clock, LogControl, LogStore, Metrics, Outcome, PortError};

/// `LogControl` that stores settings in memory and records every successful apply.
#[derive(Debug, Clone)]
pub struct FakeLogControl {
    current: Rc<RefCell<LogSettings>>,
    applied: Rc<RefCell<Vec<LogSettings>>>,
    fail_with: Rc<RefCell<Option<String>>>,
}

impl FakeLogControl {
    /// Starts with `settings` active.
    pub fn new(settings: LogSettings) -> Self {
        Self {
            current: Rc::new(RefCell::new(settings)),
            applied: Rc::new(RefCell::new(Vec::new())),
            fail_with: Rc::new(RefCell::new(None)),
        }
    }

    /// Makes every later `apply` fail with `message`.
    pub fn fail_with(&self, message: &str) {
        *self.fail_with.borrow_mut() = Some(message.to_owned());
    }

    /// Every settings value applied so far.
    pub fn applied(&self) -> Vec<LogSettings> {
        self.applied.borrow().clone()
    }
}

impl LogControl for FakeLogControl {
    fn current(&self) -> LogSettings {
        self.current.borrow().clone()
    }

    fn apply(&self, settings: &LogSettings) -> Result<(), PortError> {
        if let Some(message) = self.fail_with.borrow().clone() {
            return Err(PortError(message));
        }
        *self.current.borrow_mut() = settings.clone();
        self.applied.borrow_mut().push(settings.clone());
        Ok(())
    }
}

/// `LogStore` over an in-memory list; records the directory it was asked to read.
#[derive(Debug, Clone, Default)]
pub struct FakeLogStore {
    records: Rc<Vec<LogRecord>>,
    queried_directories: Rc<RefCell<Vec<PathBuf>>>,
}

impl FakeLogStore {
    /// Store holding `records`, oldest first.
    pub fn with_records(records: Vec<LogRecord>) -> Self {
        Self { records: Rc::new(records), queried_directories: Rc::default() }
    }

    /// Directories passed to `query`, in call order.
    pub fn queried_directories(&self) -> Vec<PathBuf> {
        self.queried_directories.borrow().clone()
    }
}

impl LogStore for FakeLogStore {
    fn query(&self, directory: &Path, query: &LogQuery) -> Result<LogQueryResult, PortError> {
        self.queried_directories.borrow_mut().push(directory.to_path_buf());
        let matching: Vec<LogRecord> = self.records.iter().filter(|r| query.matches(r)).cloned().collect();
        let truncated = matching.len() > query.limit;
        let records = matching[matching.len().saturating_sub(query.limit)..].to_vec();
        Ok(LogQueryResult { records, skipped_lines: 0, truncated })
    }
}

/// One `Metrics::record_command` call.
pub type CommandMetric = (&'static str, Outcome, Duration);

/// `Metrics` that remembers every call.
#[derive(Debug, Clone, Default)]
pub struct RecordingMetrics {
    calls: Rc<RefCell<Vec<CommandMetric>>>,
}

impl RecordingMetrics {
    /// Calls so far.
    pub fn calls(&self) -> Vec<CommandMetric> {
        self.calls.borrow().clone()
    }
}

impl Metrics for RecordingMetrics {
    fn record_command(&self, kind: &'static str, outcome: Outcome, duration: Duration) {
        self.calls.borrow_mut().push((kind, outcome, duration));
    }
}

/// `Clock` that only moves when told to.
#[derive(Debug, Clone)]
pub struct FakeClock {
    base: Instant,
    offset: Rc<Cell<Duration>>,
}

impl FakeClock {
    /// Clock frozen at the current instant.
    pub fn new() -> Self {
        Self { base: Instant::now(), offset: Rc::new(Cell::new(Duration::ZERO)) }
    }

    /// Moves the clock forward.
    pub fn advance(&self, by: Duration) {
        self.offset.set(self.offset.get() + by);
    }
}

impl Default for FakeClock {
    fn default() -> Self {
        Self::new()
    }
}

impl Clock for FakeClock {
    fn now(&self) -> Instant {
        self.base + self.offset.get()
    }
}
```

Replace `crates/application/src/lib.rs`:

```rust
//! Application layer: use cases, the command layer, middleware and ports.
//!
//! Everything a user (or later the MCP interface) does enters as a [`Command`]. See the
//! architecture spec, sections 2 and 3.

mod command;
mod diagnostics;
mod error;
mod event;
mod ports;

#[cfg(any(test, feature = "fakes"))]
pub mod fakes;

pub use command::{Command, CommandId};
pub use diagnostics::{
    LogLevel, LogQuery, LogQueryResult, LogRecord, LogSettings, QueryError, SettingsError,
};
pub use error::AppError;
pub use event::Event;
pub use ports::{Clock, LogControl, LogStore, Metrics, Outcome, PortError};
```

- [ ] **Step 8: Add a fake-store test and run everything**

Append to `crates/application/src/fakes.rs`:

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use crate::diagnostics::LogLevel;
    use std::collections::BTreeMap;

    #[test]
    fn fake_store_returns_newest_matches_up_to_limit() {
        let records = (0..5)
            .map(|i| LogRecord {
                timestamp_unix_ms: i,
                level: LogLevel::Info,
                target: "t".into(),
                message: format!("m{i}"),
                command_id: None,
                fields: BTreeMap::new(),
            })
            .collect();
        let store = FakeLogStore::with_records(records);
        let result = store.query(Path::new("/logs"), &LogQuery { limit: 2, ..LogQuery::recent() }).unwrap();
        assert_eq!(result.records.iter().map(|r| r.message.as_str()).collect::<Vec<_>>(), ["m3", "m4"]);
        assert!(result.truncated);
        assert_eq!(store.queried_directories(), vec![PathBuf::from("/logs")]);
    }
}
```

Run: `cargo test -p infamous-application && cargo clippy --workspace --all-targets --all-features -- -D warnings && cargo xtask arch-check`
Expected: PASS (8 tests), clippy clean, `arch-check: ok`.

- [ ] **Step 9: Commit**

```bash
git add Cargo.toml Cargo.lock crates/application/
git commit -m "feat(application): add diagnostics vocabulary, commands, events, errors, ports and fakes"
```

---

### Task 5: Command pipeline, `Application::execute` and the diagnostics handler

**Files:**
- Create: `crates/application/src/pipeline.rs`, `src/app.rs`, `src/diagnostics_handler.rs`
- Modify: `crates/application/src/lib.rs`

**Interfaces:**
- Consumes: everything Task 4 produces.
- Produces:
  - `trait CommandHandler { fn handle(&mut self, id: CommandId, command: &Command) -> Result<Vec<Event>, AppError>; }`
  - `trait Middleware { fn handle(&mut self, id: CommandId, command: &Command, next: Next<'_>) -> Result<Vec<Event>, AppError>; }`
  - `struct Next<'a>` with `pub fn run(self, id: CommandId, command: &Command) -> Result<Vec<Event>, AppError>`
  - `struct Pipeline` with `Pipeline::new(impl CommandHandler + 'static) -> Pipeline`,
    `with(self, impl Middleware + 'static) -> Pipeline` (first added = outermost),
    `dispatch(&mut self, CommandId, &Command) -> Result<Vec<Event>, AppError>`
  - `struct Application` with `Application::new(Pipeline) -> Application`,
    `execute(&mut self, Command) -> Result<Vec<Event>, AppError>` (ids start at 1, increase by 1)
  - `struct DiagnosticsHandler<C: LogControl, S: LogStore>` with
    `DiagnosticsHandler::new(control: C, store: S) -> Self`; implements `CommandHandler`.

- [ ] **Step 1: Write the failing tests**

`crates/application/src/diagnostics_handler.rs` (tests only for now):

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use crate::fakes::{FakeLogControl, FakeLogStore};
    use crate::{AppError, Command, CommandId, Event, LogQuery, LogSettings, SettingsError};
    use std::path::PathBuf;

    fn settings() -> LogSettings {
        LogSettings::with_directory(PathBuf::from("/var/log/infamous"))
    }

    fn handler(control: &FakeLogControl, store: &FakeLogStore) -> DiagnosticsHandler<FakeLogControl, FakeLogStore> {
        DiagnosticsHandler::new(control.clone(), store.clone())
    }

    #[test]
    fn get_reports_current_settings() {
        let control = FakeLogControl::new(settings());
        let events = handler(&control, &FakeLogStore::default()).handle(CommandId(1), &Command::GetLogSettings).unwrap();
        assert_eq!(events, vec![Event::LogSettingsReported(settings())]);
    }

    #[test]
    fn valid_settings_are_applied_and_announced() {
        let control = FakeLogControl::new(settings());
        let new = LogSettings { level: crate::LogLevel::Debug, ..settings() };
        let events = handler(&control, &FakeLogStore::default())
            .handle(CommandId(1), &Command::SetLogSettings(new.clone()))
            .unwrap();
        assert_eq!(events, vec![Event::LogSettingsChanged(new.clone())]);
        assert_eq!(control.applied(), vec![new]);
    }

    #[test]
    fn invalid_settings_are_rejected_and_not_applied() {
        let control = FakeLogControl::new(settings());
        let bad = LogSettings { retention_days: 0, ..settings() };
        let result = handler(&control, &FakeLogStore::default()).handle(CommandId(1), &Command::SetLogSettings(bad));
        assert_eq!(result, Err(AppError::InvalidSettings(SettingsError::RetentionOutOfRange(0))));
        assert!(control.applied().is_empty());
        assert_eq!(control.current(), settings());
    }

    #[test]
    fn adapter_failure_becomes_port_error() {
        let control = FakeLogControl::new(settings());
        control.fail_with("disk full");
        let result = handler(&control, &FakeLogStore::default()).handle(CommandId(1), &Command::SetLogSettings(settings()));
        assert_eq!(result, Err(AppError::Port { port: "LogControl", message: "disk full".into() }));
    }

    #[test]
    fn query_reads_from_the_active_log_directory() {
        let control = FakeLogControl::new(settings());
        let store = FakeLogStore::default();
        let events = handler(&control, &store).handle(CommandId(1), &Command::QueryLogs(LogQuery::recent())).unwrap();
        assert!(matches!(events.as_slice(), [Event::LogsQueried(_)]));
        assert_eq!(store.queried_directories(), vec![PathBuf::from("/var/log/infamous")]);
    }

    #[test]
    fn invalid_query_is_rejected_before_reading() {
        let control = FakeLogControl::new(settings());
        let store = FakeLogStore::default();
        let query = LogQuery { limit: 0, ..LogQuery::recent() };
        let result = handler(&control, &store).handle(CommandId(1), &Command::QueryLogs(query));
        assert!(matches!(result, Err(AppError::InvalidQuery(_))));
        assert!(store.queried_directories().is_empty());
    }
}
```

`crates/application/src/pipeline.rs` (tests only for now):

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use crate::{AppError, Command, CommandId, Event, PortError};
    use std::cell::RefCell;
    use std::rc::Rc;

    type Log = Rc<RefCell<Vec<String>>>;

    struct Recording {
        name: &'static str,
        log: Log,
    }

    impl Middleware for Recording {
        fn handle(&mut self, id: CommandId, command: &Command, next: Next<'_>) -> Result<Vec<Event>, AppError> {
            self.log.borrow_mut().push(format!("{}-before-{}", self.name, id.0));
            let result = next.run(id, command);
            self.log.borrow_mut().push(format!("{}-after", self.name));
            result
        }
    }

    struct Refuse;

    impl Middleware for Refuse {
        fn handle(&mut self, _: CommandId, _: &Command, _: Next<'_>) -> Result<Vec<Event>, AppError> {
            Err(AppError::Port { port: "Refuse", message: PortError("no".into()).0 })
        }
    }

    struct Handler {
        log: Log,
    }

    impl CommandHandler for Handler {
        fn handle(&mut self, _: CommandId, _: &Command) -> Result<Vec<Event>, AppError> {
            self.log.borrow_mut().push("handler".into());
            Ok(vec![])
        }
    }

    #[test]
    fn middleware_runs_outermost_first_around_the_handler() {
        let log: Log = Rc::default();
        let mut pipeline = Pipeline::new(Handler { log: log.clone() })
            .with(Recording { name: "a", log: log.clone() })
            .with(Recording { name: "b", log: log.clone() });
        pipeline.dispatch(CommandId(3), &Command::GetLogSettings).unwrap();
        assert_eq!(*log.borrow(), ["a-before-3", "b-before-3", "handler", "b-after", "a-after"]);
    }

    #[test]
    fn middleware_can_stop_a_command_before_the_handler() {
        let log: Log = Rc::default();
        let mut pipeline = Pipeline::new(Handler { log: log.clone() }).with(Refuse);
        assert!(pipeline.dispatch(CommandId(1), &Command::GetLogSettings).is_err());
        assert!(log.borrow().is_empty());
    }

    #[test]
    fn application_numbers_commands_from_one() {
        let log: Log = Rc::default();
        let pipeline = Pipeline::new(Handler { log: log.clone() }).with(Recording { name: "m", log: log.clone() });
        let mut app = crate::Application::new(pipeline);
        app.execute(Command::GetLogSettings).unwrap();
        app.execute(Command::GetLogSettings).unwrap();
        let ids: Vec<String> = log.borrow().iter().filter(|e| e.starts_with("m-before")).cloned().collect();
        assert_eq!(ids, ["m-before-1", "m-before-2"]);
    }
}
```

Add to `lib.rs` below `mod command;`: `mod app; mod diagnostics_handler; mod pipeline;` and to the
exports: `pub use app::Application; pub use diagnostics_handler::DiagnosticsHandler;
pub use pipeline::{CommandHandler, Middleware, Next, Pipeline};`. Create `src/app.rs` empty.

- [ ] **Step 2: Run the tests to verify they fail**

Run: `cargo test -p infamous-application`
Expected: FAIL to compile (`Pipeline`, `Middleware`, `DiagnosticsHandler`, `Application` not found).

- [ ] **Step 3: Implement the pipeline above its tests**

```rust
//! Command pipeline: middleware decorators around one command handler (spec section 3.1).

use crate::{AppError, Command, CommandId, Event};

/// Executes commands. Exactly one handler sits at the end of a pipeline.
pub trait CommandHandler {
    /// Handles `command`; on error, state must be unchanged.
    fn handle(&mut self, id: CommandId, command: &Command) -> Result<Vec<Event>, AppError>;
}

/// A decorator around the rest of the pipeline (tracing, metrics, later audit and usage).
pub trait Middleware {
    /// Handles `command`, usually by calling `next.run(id, command)` once.
    fn handle(&mut self, id: CommandId, command: &Command, next: Next<'_>) -> Result<Vec<Event>, AppError>;
}

/// The remaining middleware and the handler.
pub struct Next<'a> {
    rest: &'a mut [Box<dyn Middleware>],
    handler: &'a mut dyn CommandHandler,
}

impl Next<'_> {
    /// Passes the command to the next middleware, or to the handler if none is left.
    pub fn run(self, id: CommandId, command: &Command) -> Result<Vec<Event>, AppError> {
        match self.rest.split_first_mut() {
            Some((first, rest)) => first.handle(id, command, Next { rest, handler: self.handler }),
            None => self.handler.handle(id, command),
        }
    }
}

/// Middleware chain plus handler.
pub struct Pipeline {
    middleware: Vec<Box<dyn Middleware>>,
    handler: Box<dyn CommandHandler>,
}

impl Pipeline {
    /// Pipeline with no middleware.
    pub fn new(handler: impl CommandHandler + 'static) -> Self {
        Self { middleware: Vec::new(), handler: Box::new(handler) }
    }

    /// Adds middleware inside the ones added before it (first added = outermost).
    #[must_use]
    pub fn with(mut self, middleware: impl Middleware + 'static) -> Self {
        self.middleware.push(Box::new(middleware));
        self
    }

    /// Runs `command` through all middleware and the handler.
    pub fn dispatch(&mut self, id: CommandId, command: &Command) -> Result<Vec<Event>, AppError> {
        Next { rest: &mut self.middleware, handler: self.handler.as_mut() }.run(id, command)
    }
}
```

`crates/application/src/app.rs`:

```rust
//! The application's single entry point (spec section 2).

use crate::{AppError, Command, CommandId, Event, Pipeline};

/// Owns the command pipeline and numbers every command.
pub struct Application {
    pipeline: Pipeline,
    next_id: u64,
}

impl Application {
    /// Application running commands through `pipeline`.
    pub fn new(pipeline: Pipeline) -> Self {
        Self { pipeline, next_id: 1 }
    }

    /// Executes one command. On error nothing changed.
    pub fn execute(&mut self, command: Command) -> Result<Vec<Event>, AppError> {
        let id = CommandId(self.next_id);
        self.next_id += 1;
        self.pipeline.dispatch(id, &command)
    }
}
```

`crates/application/src/diagnostics_handler.rs`, above its tests:

```rust
//! Handles the diagnostics commands (spec section 3).

use crate::{AppError, Command, CommandHandler, CommandId, Event, LogControl, LogStore};

/// Executes `GetLogSettings`, `SetLogSettings` and `QueryLogs`.
pub struct DiagnosticsHandler<C, S> {
    control: C,
    store: S,
}

impl<C: LogControl, S: LogStore> DiagnosticsHandler<C, S> {
    /// Handler using `control` for settings and `store` for queries.
    pub fn new(control: C, store: S) -> Self {
        Self { control, store }
    }
}

impl<C: LogControl, S: LogStore> CommandHandler for DiagnosticsHandler<C, S> {
    fn handle(&mut self, _id: CommandId, command: &Command) -> Result<Vec<Event>, AppError> {
        match command {
            Command::GetLogSettings => Ok(vec![Event::LogSettingsReported(self.control.current())]),
            Command::SetLogSettings(settings) => {
                settings.validate()?;
                self.control
                    .apply(settings)
                    .map_err(|e| AppError::Port { port: "LogControl", message: e.0 })?;
                Ok(vec![Event::LogSettingsChanged(settings.clone())])
            }
            Command::QueryLogs(query) => {
                query.validate()?;
                let directory = self.control.current().directory;
                let result = self
                    .store
                    .query(&directory, query)
                    .map_err(|e| AppError::Port { port: "LogStore", message: e.0 })?;
                Ok(vec![Event::LogsQueried(result)])
            }
        }
    }
}
```

- [ ] **Step 4: Run the tests to verify they pass**

Run: `cargo test -p infamous-application`
Expected: PASS (17 tests).

- [ ] **Step 5: Lint and commit**

Run: `cargo clippy --workspace --all-targets --all-features -- -D warnings && cargo fmt --all --check`
Expected: clean.

```bash
git add crates/application/
git commit -m "feat(application): add command pipeline, Application::execute and diagnostics handler"
```

---

### Task 6: Tracing and metrics middleware

**Files:**
- Create: `crates/application/src/middleware.rs`
- Modify: `crates/application/src/lib.rs`, `crates/application/Cargo.toml` (dev-dependencies),
  `Cargo.toml` (workspace dep `tracing-subscriber`)

**Interfaces:**
- Consumes: `Middleware`, `Next`, `Metrics`, `Clock`, `Outcome` (Tasks 4–5).
- Produces: `TracingMiddleware` (unit struct; opens span `command` with fields `command.id`,
  `command.kind`; logs `outcome`); `MetricsMiddleware<M: Metrics, C: Clock>` with
  `MetricsMiddleware::new(metrics: M, clock: C) -> Self`.

- [ ] **Step 1: Add the dev-dependencies**

Root `Cargo.toml` `[workspace.dependencies]`:

```toml
tracing-subscriber = { version = "0.3", features = ["env-filter", "json", "registry"] }
```

`crates/application/Cargo.toml`:

```toml
[dev-dependencies]
serde_json.workspace = true
tracing-subscriber.workspace = true
```

- [ ] **Step 2: Write the failing tests**

`crates/application/src/middleware.rs` (tests only for now):

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use crate::fakes::{FakeClock, RecordingMetrics};
    use crate::{AppError, Command, CommandHandler, CommandId, Event, Outcome, Pipeline};
    use std::io::Write;
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    struct Succeed;
    impl CommandHandler for Succeed {
        fn handle(&mut self, _: CommandId, _: &Command) -> Result<Vec<Event>, AppError> {
            Ok(vec![])
        }
    }

    struct Fail;
    impl CommandHandler for Fail {
        fn handle(&mut self, _: CommandId, _: &Command) -> Result<Vec<Event>, AppError> {
            Err(AppError::Port { port: "Test", message: "boom".into() })
        }
    }

    struct Slow(FakeClock);
    impl CommandHandler for Slow {
        fn handle(&mut self, _: CommandId, _: &Command) -> Result<Vec<Event>, AppError> {
            self.0.advance(Duration::from_millis(5));
            Ok(vec![])
        }
    }

    #[derive(Clone, Default)]
    struct Buffer(Arc<Mutex<Vec<u8>>>);
    impl Write for Buffer {
        fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(data);
            Ok(data.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    fn captured_lines(run: impl FnOnce()) -> Vec<serde_json::Value> {
        let buffer = Buffer::default();
        let writer = buffer.clone();
        let subscriber = tracing_subscriber::fmt().json().with_writer(move || writer.clone()).finish();
        tracing::subscriber::with_default(subscriber, run);
        let bytes = buffer.0.lock().unwrap().clone();
        String::from_utf8(bytes).unwrap().lines().map(|l| serde_json::from_str(l).unwrap()).collect()
    }

    #[test]
    fn tracing_middleware_logs_inside_a_command_span() {
        let lines = captured_lines(|| {
            Pipeline::new(Succeed).with(TracingMiddleware).dispatch(CommandId(9), &Command::GetLogSettings).unwrap();
        });
        let line = lines.last().unwrap();
        assert_eq!(line["span"]["name"], "command");
        assert_eq!(line["span"]["command.id"], 9);
        assert_eq!(line["span"]["command.kind"], "GetLogSettings");
        assert_eq!(line["fields"]["outcome"], "ok");
    }

    #[test]
    fn tracing_middleware_logs_failures_as_warnings_and_passes_the_error_on() {
        let mut result = None;
        let lines = captured_lines(|| {
            result = Some(Pipeline::new(Fail).with(TracingMiddleware).dispatch(CommandId(1), &Command::GetLogSettings));
        });
        assert!(result.unwrap().is_err());
        let line = lines.last().unwrap();
        assert_eq!(line["level"], "WARN");
        assert_eq!(line["fields"]["outcome"], "error");
        assert_eq!(line["fields"]["error"], "Test failed: boom");
    }

    #[test]
    fn metrics_middleware_records_kind_outcome_and_duration() {
        let clock = FakeClock::new();
        let metrics = RecordingMetrics::default();
        let mut pipeline = Pipeline::new(Slow(clock.clone())).with(MetricsMiddleware::new(metrics.clone(), clock));
        pipeline.dispatch(CommandId(1), &Command::GetLogSettings).unwrap();
        assert_eq!(metrics.calls(), vec![("GetLogSettings", Outcome::Ok, Duration::from_millis(5))]);
    }

    #[test]
    fn metrics_middleware_records_failures() {
        let metrics = RecordingMetrics::default();
        let mut pipeline = Pipeline::new(Fail).with(MetricsMiddleware::new(metrics.clone(), FakeClock::new()));
        assert!(pipeline.dispatch(CommandId(1), &Command::GetLogSettings).is_err());
        assert_eq!(metrics.calls(), vec![("GetLogSettings", Outcome::Error, Duration::ZERO)]);
    }
}
```

Add `mod middleware;` and `pub use middleware::{MetricsMiddleware, TracingMiddleware};` to
`lib.rs`.

- [ ] **Step 3: Run the tests to verify they fail**

Run: `cargo test -p infamous-application middleware`
Expected: FAIL to compile (`TracingMiddleware`, `MetricsMiddleware` not found).

- [ ] **Step 4: Implement the middleware above the tests**

```rust
//! Standard middleware: tracing spans and metrics for every command (spec section 3.1).

use crate::{AppError, Clock, Command, CommandId, Event, Metrics, Middleware, Next, Outcome};

/// Runs each command inside a `command` span carrying `command.id` and `command.kind`, and logs
/// its outcome. Every log line written while the command runs inherits these fields.
#[derive(Debug, Clone, Copy, Default)]
pub struct TracingMiddleware;

impl Middleware for TracingMiddleware {
    fn handle(&mut self, id: CommandId, command: &Command, next: Next<'_>) -> Result<Vec<Event>, AppError> {
        let span = tracing::info_span!("command", command.id = id.0, command.kind = command.kind());
        let _entered = span.enter();
        let result = next.run(id, command);
        match &result {
            Ok(events) => tracing::info!(outcome = "ok", events = events.len(), "command finished"),
            Err(error) => tracing::warn!(outcome = "error", error = %error, "command failed"),
        }
        result
    }
}

/// Records `command.count` and `command.duration` for every command.
pub struct MetricsMiddleware<M, C> {
    metrics: M,
    clock: C,
}

impl<M: Metrics, C: Clock> MetricsMiddleware<M, C> {
    /// Middleware reporting to `metrics`, timing with `clock`.
    pub fn new(metrics: M, clock: C) -> Self {
        Self { metrics, clock }
    }
}

impl<M: Metrics, C: Clock> Middleware for MetricsMiddleware<M, C> {
    fn handle(&mut self, id: CommandId, command: &Command, next: Next<'_>) -> Result<Vec<Event>, AppError> {
        let started = self.clock.now();
        let result = next.run(id, command);
        let duration = self.clock.now().saturating_duration_since(started);
        let outcome = if result.is_ok() { Outcome::Ok } else { Outcome::Error };
        self.metrics.record_command(command.kind(), outcome, duration);
        result
    }
}
```

- [ ] **Step 5: Run the tests to verify they pass**

Run: `cargo test -p infamous-application`
Expected: PASS (21 tests). If the JSON assertions fail because the tracing-subscriber JSON
format nests fields differently, print one captured line (`dbg!` in the test temporarily) and
adjust only the JSON paths in the test, not the middleware.

- [ ] **Step 6: Lint and commit**

Run: `cargo clippy --workspace --all-targets --all-features -- -D warnings && cargo fmt --all --check && cargo xtask arch-check`
Expected: clean, `arch-check: ok`.

```bash
git add Cargo.toml Cargo.lock crates/application/
git commit -m "feat(application): add tracing and metrics middleware"
```

---

### Task 7: Logging adapter — JSON Lines schema, file rotation, runtime settings

**Files:**
- Create: `crates/adapters/logging/Cargo.toml`, `src/lib.rs`, `src/filter.rs`, `src/writer.rs`,
  `src/json_layer.rs`
- Modify: `Cargo.toml` (member, workspace deps)

**Interfaces:**
- Consumes: `LogSettings`, `LogLevel`, `LogControl`, `PortError` (Task 4).
- Produces (crate `infamous_adapter_logging`):
  - `StaticFields::new(session_id: impl Into<String>, service_version: impl Into<String>) -> StaticFields`
  - `LoggingConfig::new(settings: LogSettings, fields: StaticFields) -> LoggingConfig`
  - `build(config: &LoggingConfig) -> Result<(tracing::Dispatch, LoggingRuntime), LoggingError>`
  - `LoggingRuntime` (`Clone`): implements `LogControl`; `status(&self) -> LoggingStatus`;
    `shutdown(&self)` (flushes and closes the file writer).
  - `LoggingStatus { Writing(PathBuf), Degraded { reason: String } }`
  - `LoggingError { InvalidSettings(SettingsError), Filter(String) }`
  - `FILE_PREFIX = "infamous"`, `FILE_SUFFIX = "jsonl"`; files are named
    `infamous.YYYY-MM-DD.jsonl`.
  - Log line fields (schema 1): `log.schema_version`, `service.name` (`"infamous-audio"`),
    `service.version`, `session.id`, `os.type`, `timestamp` (RFC 3339), `level` (lowercase),
    `target`, `message`, `trace_id` (32 hex), `span_id` (16 hex), all span fields (e.g.
    `command.id`, `command.kind`), all event fields.

- [ ] **Step 1: Write the failing tests**

Register the crate: add `"crates/adapters/logging"` to `members`, and to
`[workspace.dependencies]`:

```toml
infamous-adapter-logging = { path = "crates/adapters/logging" }
tracing-appender = "0.2"
time = { version = "0.3", features = ["formatting", "parsing"] }
uuid = { version = "1", features = ["v4"] }
tempfile = "3"
```

`crates/adapters/logging/Cargo.toml`:

```toml
[package]
name = "infamous-adapter-logging"
description = "tracing-based logging: JSON Lines files, runtime settings, log queries, OTLP export."
version.workspace = true
edition.workspace = true
rust-version.workspace = true
license.workspace = true
publish.workspace = true

[dependencies]
infamous-application.workspace = true
serde_json.workspace = true
thiserror.workspace = true
time.workspace = true
tracing.workspace = true
tracing-appender.workspace = true
tracing-subscriber.workspace = true
uuid.workspace = true

[dev-dependencies]
tempfile.workspace = true

[lints]
workspace = true
```

`crates/adapters/logging/src/lib.rs` — write the public API stubs' tests first:

```rust
//! Logging adapter: a `tracing` subscriber that writes JSON Lines files with the schema of
//! architecture spec section 3.2, applies `LogSettings` at runtime and answers log queries.

mod filter;
mod json_layer;
mod writer;

#[cfg(test)]
mod tests {
    use super::*;
    use infamous_application::{LogControl, LogLevel, LogSettings};
    use std::path::Path;

    fn config(dir: &Path) -> LoggingConfig {
        LoggingConfig::new(
            LogSettings::with_directory(dir.to_path_buf()),
            StaticFields::new("session-1", "0.11.0"),
        )
    }

    fn lines(dir: &Path) -> Vec<serde_json::Value> {
        let mut out = Vec::new();
        let mut files: Vec<_> = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().path()).collect();
        files.sort();
        for file in files {
            for line in std::fs::read_to_string(file).unwrap().lines() {
                out.push(serde_json::from_str(line).unwrap());
            }
        }
        out
    }

    #[test]
    fn writes_one_json_line_per_event_with_the_schema_fields() {
        let dir = tempfile::tempdir().unwrap();
        let (dispatch, runtime) = build(&config(dir.path())).unwrap();
        tracing::dispatcher::with_default(&dispatch, || {
            let span = tracing::info_span!("command", command.id = 4_u64, command.kind = "QueryLogs");
            let _entered = span.enter();
            tracing::info!(outcome = "ok", "command finished");
        });
        runtime.shutdown();
        let lines = lines(dir.path());
        assert_eq!(lines.len(), 1);
        let line = &lines[0];
        assert_eq!(line["log.schema_version"], 1);
        assert_eq!(line["service.name"], "infamous-audio");
        assert_eq!(line["service.version"], "0.11.0");
        assert_eq!(line["session.id"], "session-1");
        assert_eq!(line["os.type"], std::env::consts::OS);
        assert_eq!(line["level"], "info");
        assert_eq!(line["message"], "command finished");
        assert_eq!(line["outcome"], "ok");
        assert_eq!(line["command.id"], 4);
        assert_eq!(line["command.kind"], "QueryLogs");
        let timestamp = line["timestamp"].as_str().unwrap();
        assert!(time::OffsetDateTime::parse(timestamp, &time::format_description::well_known::Rfc3339).is_ok());
        assert_eq!(line["trace_id"].as_str().unwrap().len(), 32);
        assert_eq!(line["span_id"].as_str().unwrap().len(), 16);
    }

    #[test]
    fn events_in_one_root_span_share_a_trace_id() {
        let dir = tempfile::tempdir().unwrap();
        let (dispatch, runtime) = build(&config(dir.path())).unwrap();
        tracing::dispatcher::with_default(&dispatch, || {
            for _ in 0..2 {
                let root = tracing::info_span!("command");
                let _r = root.enter();
                tracing::info!("first");
                let child = tracing::info_span!("job");
                let _c = child.enter();
                tracing::info!("second");
            }
        });
        runtime.shutdown();
        let lines = lines(dir.path());
        assert_eq!(lines.len(), 4);
        assert_eq!(lines[0]["trace_id"], lines[1]["trace_id"]);
        assert_ne!(lines[0]["span_id"], lines[1]["span_id"]);
        assert_ne!(lines[0]["trace_id"], lines[2]["trace_id"]);
    }

    #[test]
    fn level_changes_apply_at_runtime() {
        let dir = tempfile::tempdir().unwrap();
        let mut cfg = config(dir.path());
        cfg.settings.level = LogLevel::Warn;
        let (dispatch, runtime) = build(&cfg).unwrap();
        tracing::dispatcher::with_default(&dispatch, || {
            tracing::info!("hidden");
            runtime.apply(&LogSettings { level: LogLevel::Info, ..cfg.settings.clone() }).unwrap();
            tracing::info!("visible");
        });
        runtime.shutdown();
        let messages: Vec<_> = lines(dir.path()).iter().map(|l| l["message"].clone()).collect();
        assert_eq!(messages, ["visible"]);
        assert_eq!(runtime.current().level, LogLevel::Info);
    }

    #[test]
    fn disabled_logging_writes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let mut cfg = config(dir.path());
        cfg.settings.enabled = false;
        let (dispatch, runtime) = build(&cfg).unwrap();
        tracing::dispatcher::with_default(&dispatch, || tracing::error!("not written"));
        runtime.shutdown();
        assert!(lines(dir.path()).is_empty());
    }

    #[test]
    fn directory_changes_apply_at_runtime() {
        let first = tempfile::tempdir().unwrap();
        let second = tempfile::tempdir().unwrap();
        let cfg = config(first.path());
        let (dispatch, runtime) = build(&cfg).unwrap();
        tracing::dispatcher::with_default(&dispatch, || {
            tracing::info!("one");
            runtime
                .apply(&LogSettings { directory: second.path().to_path_buf(), ..cfg.settings.clone() })
                .unwrap();
            tracing::info!("two");
        });
        runtime.shutdown();
        assert_eq!(lines(first.path())[0]["message"], "one");
        assert_eq!(lines(second.path())[0]["message"], "two");
        assert_eq!(runtime.status(), LoggingStatus::Writing(second.path().to_path_buf()));
    }

    #[test]
    fn unwritable_directory_degrades_to_stderr() {
        let dir = tempfile::tempdir().unwrap();
        let blocker = dir.path().join("not-a-directory");
        std::fs::write(&blocker, b"x").unwrap();
        let (dispatch, runtime) = build(&config(&blocker)).unwrap();
        tracing::dispatcher::with_default(&dispatch, || tracing::info!("still running"));
        runtime.shutdown();
        assert!(matches!(runtime.status(), LoggingStatus::Degraded { .. }));
    }

    #[test]
    fn invalid_settings_are_rejected_at_build() {
        let mut cfg = config(Path::new("/tmp"));
        cfg.settings.retention_days = 0;
        assert!(matches!(build(&cfg), Err(LoggingError::InvalidSettings(_))));
    }
}
```

`crates/adapters/logging/src/filter.rs` — tests first:

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use infamous_application::{LogLevel, LogSettings};
    use std::path::PathBuf;

    #[test]
    fn global_level_and_module_levels_become_directives() {
        let mut s = LogSettings::with_directory(PathBuf::from("/l"));
        s.level = LogLevel::Warn;
        s.module_levels.insert("infamous_adapter_engine".into(), LogLevel::Debug);
        assert_eq!(directives(&s), "warn,infamous_adapter_engine=debug");
    }

    #[test]
    fn disabled_means_off() {
        let s = LogSettings { enabled: false, ..LogSettings::with_directory(PathBuf::from("/l")) };
        assert_eq!(directives(&s), "off");
    }
}
```

- [ ] **Step 2: Run the tests to verify they fail**

Run: `cargo test -p infamous-adapter-logging`
Expected: FAIL to compile (`build`, `LoggingConfig`, `directives`, … not found).

- [ ] **Step 3: Implement `filter.rs` above its tests**

```rust
//! Converts `LogSettings` into `EnvFilter` directives.

use infamous_application::LogSettings;

/// `EnvFilter` directive string for `settings`, e.g. `"info,infamous_adapter_engine=debug"`.
pub fn directives(settings: &LogSettings) -> String {
    if !settings.enabled {
        return "off".to_owned();
    }
    let mut parts = vec![settings.level.to_string()];
    parts.extend(settings.module_levels.iter().map(|(module, level)| format!("{module}={level}")));
    parts.join(",")
}
```

- [ ] **Step 4: Implement `writer.rs`**

```rust
//! A writer that can switch log directories at runtime and falls back to stderr.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use tracing_appender::non_blocking::{NonBlocking, WorkerGuard};
use tracing_appender::rolling::{RollingFileAppender, Rotation};
use tracing_subscriber::fmt::MakeWriter;

/// File name prefix: files are `infamous.YYYY-MM-DD.jsonl`.
pub const FILE_PREFIX: &str = "infamous";
/// File name suffix.
pub const FILE_SUFFIX: &str = "jsonl";

/// Where log output currently goes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoggingStatus {
    /// Writing daily files in this directory.
    Writing(PathBuf),
    /// Files could not be opened; output goes to stderr.
    Degraded {
        /// Why the files could not be opened.
        reason: String,
    },
}

enum Target {
    File { writer: NonBlocking, _guard: WorkerGuard },
    Stderr,
}

/// Shared, switchable destination for log lines.
#[derive(Clone)]
pub struct SwitchableWriter {
    target: Arc<Mutex<Target>>,
}

impl SwitchableWriter {
    /// Writer for `directory`; degrades to stderr if the directory is unusable.
    pub fn open(directory: &Path, retention_days: u32) -> (Self, LoggingStatus) {
        let writer = Self { target: Arc::new(Mutex::new(Target::Stderr)) };
        let status = writer.switch_to(directory, retention_days);
        (writer, status)
    }

    /// Moves output to `directory`; the previous file is flushed and closed.
    pub fn switch_to(&self, directory: &Path, retention_days: u32) -> LoggingStatus {
        match open_files(directory, retention_days) {
            Ok((writer, guard)) => {
                *self.lock() = Target::File { writer, _guard: guard };
                LoggingStatus::Writing(directory.to_path_buf())
            }
            Err(reason) => {
                *self.lock() = Target::Stderr;
                LoggingStatus::Degraded { reason }
            }
        }
    }

    /// Flushes and closes the file; later output goes to stderr.
    pub fn close(&self) {
        *self.lock() = Target::Stderr;
    }

    fn lock(&self) -> MutexGuard<'_, Target> {
        self.target.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

fn open_files(directory: &Path, retention_days: u32) -> Result<(NonBlocking, WorkerGuard), String> {
    std::fs::create_dir_all(directory).map_err(|e| format!("cannot create {}: {e}", directory.display()))?;
    let appender = RollingFileAppender::builder()
        .rotation(Rotation::DAILY)
        .filename_prefix(FILE_PREFIX)
        .filename_suffix(FILE_SUFFIX)
        .max_log_files(retention_days as usize)
        .build(directory)
        .map_err(|e| format!("cannot open log files in {}: {e}", directory.display()))?;
    Ok(tracing_appender::non_blocking(appender))
}

impl<'a> MakeWriter<'a> for SwitchableWriter {
    type Writer = Box<dyn Write + 'a>;

    fn make_writer(&'a self) -> Self::Writer {
        match &*self.lock() {
            Target::File { writer, .. } => Box::new(writer.clone()),
            Target::Stderr => Box::new(std::io::stderr()),
        }
    }
}
```

- [ ] **Step 5: Implement `json_layer.rs`**

```rust
//! A `tracing` layer that writes one JSON object per event (spec section 3.2).
//!
//! `trace_id` and `span_id` are generated here so file logs correlate without OpenTelemetry.
//! When OTLP export is enabled, exported logs carry OpenTelemetry's own ids.

use std::fmt;
use std::io::Write;

use serde_json::{Map, Value};
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;
use tracing::field::{Field, Visit};
use tracing::span::{Attributes, Id, Record};
use tracing::{Event, Level, Subscriber};
use tracing_subscriber::Layer;
use tracing_subscriber::fmt::MakeWriter;
use tracing_subscriber::layer::Context;
use tracing_subscriber::registry::LookupSpan;

/// Version of the log line schema; bump when field names or meanings change.
pub const SCHEMA_VERSION: u64 = 1;

#[derive(Default)]
struct JsonVisitor(Map<String, Value>);

impl Visit for JsonVisitor {
    fn record_debug(&mut self, field: &Field, value: &dyn fmt::Debug) {
        self.0.insert(field.name().to_owned(), Value::String(format!("{value:?}")));
    }
    fn record_str(&mut self, field: &Field, value: &str) {
        self.0.insert(field.name().to_owned(), Value::String(value.to_owned()));
    }
    fn record_i64(&mut self, field: &Field, value: i64) {
        self.0.insert(field.name().to_owned(), Value::from(value));
    }
    fn record_u64(&mut self, field: &Field, value: u64) {
        self.0.insert(field.name().to_owned(), Value::from(value));
    }
    fn record_f64(&mut self, field: &Field, value: f64) {
        self.0.insert(field.name().to_owned(), Value::from(value));
    }
    fn record_bool(&mut self, field: &Field, value: bool) {
        self.0.insert(field.name().to_owned(), Value::Bool(value));
    }
}

/// Fields recorded on a span, plus its correlation ids.
struct SpanData {
    fields: Map<String, Value>,
    trace_id: String,
    span_id: String,
}

/// Writes JSON Lines to `make_writer`.
pub struct JsonLinesLayer<W> {
    make_writer: W,
    static_fields: Map<String, Value>,
}

impl<W> JsonLinesLayer<W> {
    /// Layer adding `static_fields` (service and session fields) to every line.
    pub fn new(make_writer: W, static_fields: Map<String, Value>) -> Self {
        Self { make_writer, static_fields }
    }
}

fn level_name(level: &Level) -> &'static str {
    match *level {
        Level::TRACE => "trace",
        Level::DEBUG => "debug",
        Level::INFO => "info",
        Level::WARN => "warn",
        Level::ERROR => "error",
    }
}

fn new_span_id() -> String {
    format!("{:016x}", uuid::Uuid::new_v4().as_u64_pair().0)
}

impl<S, W> Layer<S> for JsonLinesLayer<W>
where
    S: Subscriber + for<'a> LookupSpan<'a>,
    W: for<'w> MakeWriter<'w> + 'static,
{
    fn on_new_span(&self, attrs: &Attributes<'_>, id: &Id, ctx: Context<'_, S>) {
        let Some(span) = ctx.span(id) else { return };
        let mut visitor = JsonVisitor::default();
        attrs.record(&mut visitor);
        let trace_id = span
            .parent()
            .and_then(|parent| parent.extensions().get::<SpanData>().map(|d| d.trace_id.clone()))
            .unwrap_or_else(|| format!("{:032x}", uuid::Uuid::new_v4().as_u128()));
        span.extensions_mut().insert(SpanData { fields: visitor.0, trace_id, span_id: new_span_id() });
    }

    fn on_record(&self, id: &Id, values: &Record<'_>, ctx: Context<'_, S>) {
        let Some(span) = ctx.span(id) else { return };
        let mut visitor = JsonVisitor::default();
        values.record(&mut visitor);
        if let Some(data) = span.extensions_mut().get_mut::<SpanData>() {
            data.fields.extend(visitor.0);
        }
    }

    fn on_event(&self, event: &Event<'_>, ctx: Context<'_, S>) {
        let mut line = self.static_fields.clone();
        let timestamp = OffsetDateTime::now_utc().format(&Rfc3339).unwrap_or_default();
        line.insert("timestamp".into(), Value::String(timestamp));
        line.insert("level".into(), Value::String(level_name(event.metadata().level()).into()));
        line.insert("target".into(), Value::String(event.metadata().target().into()));
        if let Some(scope) = ctx.event_scope(event) {
            for span in scope.from_root() {
                if let Some(data) = span.extensions().get::<SpanData>() {
                    line.extend(data.fields.clone());
                    line.insert("trace_id".into(), Value::String(data.trace_id.clone()));
                    line.insert("span_id".into(), Value::String(data.span_id.clone()));
                }
            }
        }
        let mut visitor = JsonVisitor::default();
        event.record(&mut visitor);
        line.extend(visitor.0);
        if let Ok(mut text) = serde_json::to_string(&line) {
            text.push('\n');
            // Logging cannot report its own write failures; a failed line is dropped.
            let _ = self.make_writer.make_writer().write_all(text.as_bytes());
        }
    }
}
```

- [ ] **Step 6: Implement the public API in `lib.rs` above its tests**

Replace the top of `crates/adapters/logging/src/lib.rs` (keep the test module):

```rust
//! Logging adapter: a `tracing` subscriber that writes JSON Lines files with the schema of
//! architecture spec section 3.2, applies `LogSettings` at runtime and answers log queries.

mod filter;
mod json_layer;
mod writer;

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use infamous_application::{LogControl, LogSettings, PortError, SettingsError};
use serde_json::{Map, Value};
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::{EnvFilter, Registry, reload};

pub use json_layer::SCHEMA_VERSION;
pub use writer::{FILE_PREFIX, FILE_SUFFIX, LoggingStatus};

use filter::directives;
use json_layer::JsonLinesLayer;
use writer::SwitchableWriter;

/// Fields written on every log line (spec section 3.2).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StaticFields {
    session_id: String,
    service_version: String,
}

impl StaticFields {
    /// Fields for one process run.
    pub fn new(session_id: impl Into<String>, service_version: impl Into<String>) -> Self {
        Self { session_id: session_id.into(), service_version: service_version.into() }
    }

    fn to_map(&self) -> Map<String, Value> {
        let mut map = Map::new();
        map.insert("log.schema_version".into(), Value::from(SCHEMA_VERSION));
        map.insert("service.name".into(), Value::from("infamous-audio"));
        map.insert("service.version".into(), Value::from(self.service_version.clone()));
        map.insert("session.id".into(), Value::from(self.session_id.clone()));
        map.insert("os.type".into(), Value::from(std::env::consts::OS));
        map
    }
}

/// Everything needed to start logging.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoggingConfig {
    /// Initial log settings.
    pub settings: LogSettings,
    /// Per-process fields.
    pub fields: StaticFields,
}

impl LoggingConfig {
    /// Configuration with OTLP export disabled.
    pub fn new(settings: LogSettings, fields: StaticFields) -> Self {
        Self { settings, fields }
    }
}

/// Why logging could not start.
#[derive(Debug, thiserror::Error)]
pub enum LoggingError {
    /// The initial settings are invalid.
    #[error("invalid log settings: {0}")]
    InvalidSettings(#[from] SettingsError),
    /// The filter directives were rejected.
    #[error("invalid log filter: {0}")]
    Filter(String),
}

struct Inner {
    settings: Mutex<LogSettings>,
    filter: reload::Handle<EnvFilter, Registry>,
    writer: SwitchableWriter,
    status: Mutex<LoggingStatus>,
}

/// Handle to the running logging system; implements the `LogControl` port.
#[derive(Clone)]
pub struct LoggingRuntime {
    inner: Arc<Inner>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Builds the subscriber. The caller installs the returned `Dispatch` (globally in apps,
/// scoped in tests) and keeps the runtime to change settings and to shut down.
pub fn build(config: &LoggingConfig) -> Result<(tracing::Dispatch, LoggingRuntime), LoggingError> {
    config.settings.validate()?;
    let filter = EnvFilter::try_new(directives(&config.settings)).map_err(|e| LoggingError::Filter(e.to_string()))?;
    let (filter_layer, filter_handle) = reload::Layer::new(filter);
    let (writer, status) = SwitchableWriter::open(&config.settings.directory, config.settings.retention_days);
    let subscriber = Registry::default()
        .with(filter_layer)
        .with(JsonLinesLayer::new(writer.clone(), config.fields.to_map()));
    let runtime = LoggingRuntime {
        inner: Arc::new(Inner {
            settings: Mutex::new(config.settings.clone()),
            filter: filter_handle,
            writer,
            status: Mutex::new(status),
        }),
    };
    Ok((tracing::Dispatch::new(subscriber), runtime))
}

impl LoggingRuntime {
    /// Where output currently goes.
    pub fn status(&self) -> LoggingStatus {
        lock(&self.inner.status).clone()
    }

    /// Flushes and closes the log file. Call before the process exits.
    pub fn shutdown(&self) {
        self.inner.writer.close();
    }
}

impl LogControl for LoggingRuntime {
    fn current(&self) -> LogSettings {
        lock(&self.inner.settings).clone()
    }

    fn apply(&self, settings: &LogSettings) -> Result<(), PortError> {
        let filter = EnvFilter::try_new(directives(settings)).map_err(|e| PortError(e.to_string()))?;
        self.inner.filter.reload(filter).map_err(|e| PortError(e.to_string()))?;
        let mut current = lock(&self.inner.settings);
        if current.directory != settings.directory || current.retention_days != settings.retention_days {
            let status = self.inner.writer.switch_to(&settings.directory, settings.retention_days);
            *lock(&self.inner.status) = status;
        }
        *current = settings.clone();
        Ok(())
    }
}
```

- [ ] **Step 7: Run the tests to verify they pass**

Run: `cargo test -p infamous-adapter-logging`
Expected: PASS (9 tests).

- [ ] **Step 8: Lint and commit**

Run: `cargo clippy --workspace --all-targets --all-features -- -D warnings && cargo fmt --all --check && cargo xtask arch-check && cargo deny check`
Expected: clean, `arch-check: ok`, cargo-deny ok.

```bash
git add Cargo.toml Cargo.lock crates/adapters/logging/
git commit -m "feat(logging): add JSON Lines logging adapter with runtime settings and file rotation"
```

---

### Task 8: `FileLogStore` answers log queries from the files

**Files:**
- Create: `crates/adapters/logging/src/store.rs`, `crates/adapters/logging/tests/roundtrip.rs`
- Modify: `crates/adapters/logging/src/lib.rs` (module + export)

**Interfaces:**
- Consumes: `LogStore`, `LogQuery`, `LogQueryResult`, `LogRecord`, `LogLevel` (Task 4);
  `build`, `FILE_PREFIX`, `FILE_SUFFIX` (Task 7).
- Produces: `FileLogStore` (unit struct, `Default`, `Clone`) implementing `LogStore`. Reads
  `infamous.*.jsonl` files in name order, keeps at most `limit` records in memory, skips and
  counts unparsable lines; a missing directory yields an empty result.

- [ ] **Step 1: Write the failing tests**

`crates/adapters/logging/src/store.rs` (tests only for now):

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use infamous_application::{LogLevel, LogQuery, LogStore};
    use std::path::Path;

    fn line(ts: &str, level: &str, target: &str, message: &str, command_id: Option<u64>) -> String {
        let mut v = serde_json::json!({
            "timestamp": ts, "level": level, "target": target, "message": message, "outcome": "ok"
        });
        if let Some(id) = command_id {
            v["command.id"] = serde_json::json!(id);
        }
        v.to_string()
    }

    fn write(dir: &Path, name: &str, lines: &[String]) {
        std::fs::write(dir.join(name), lines.join("\n") + "\n").unwrap();
    }

    #[test]
    fn reads_files_in_date_order_and_parses_records() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), "infamous.2026-10-15.jsonl", &[line("2026-10-15T10:00:00Z", "info", "a", "later", Some(2))]);
        write(dir.path(), "infamous.2026-10-14.jsonl", &[line("2026-10-14T10:00:00Z", "warn", "a", "earlier", None)]);
        write(dir.path(), "unrelated.txt", &["not a log".to_owned()]);
        let result = FileLogStore.query(dir.path(), &LogQuery::recent()).unwrap();
        let messages: Vec<_> = result.records.iter().map(|r| r.message.as_str()).collect();
        assert_eq!(messages, ["earlier", "later"]);
        let later = &result.records[1];
        assert_eq!(later.level, LogLevel::Info);
        assert_eq!(later.command_id, Some(2));
        assert_eq!(later.timestamp_unix_ms, 1_792_058_400_000);
        assert_eq!(later.fields.get("outcome").map(String::as_str), Some("ok"));
        assert_eq!(result.skipped_lines, 0);
    }

    #[test]
    fn applies_the_query_filters() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), "infamous.2026-10-15.jsonl", &[
            line("2026-10-15T10:00:00Z", "info", "infamous_application", "command finished", Some(1)),
            line("2026-10-15T10:00:01Z", "warn", "infamous_application", "command failed", Some(2)),
        ]);
        let query = LogQuery { min_level: Some(LogLevel::Warn), ..LogQuery::recent() };
        let result = FileLogStore.query(dir.path(), &query).unwrap();
        assert_eq!(result.records.len(), 1);
        assert_eq!(result.records[0].command_id, Some(2));
    }

    #[test]
    fn skips_and_counts_malformed_lines() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), "infamous.2026-10-15.jsonl", &[
            line("2026-10-15T10:00:00Z", "info", "a", "good", None),
            "{not json".to_owned(),
            r#"{"timestamp":"yesterday","level":"info","target":"a","message":"bad time"}"#.to_owned(),
            r#"{"timestamp":"2026-10-15T10:00:02Z","level":"loud","target":"a","message":"bad level"}"#.to_owned(),
            r#"{"timestamp":"2026-10-15T10:00:03Z","level":"inf"#.to_owned(),
        ]);
        let result = FileLogStore.query(dir.path(), &LogQuery::recent()).unwrap();
        assert_eq!(result.records.len(), 1);
        assert_eq!(result.records[0].message, "good");
        assert_eq!(result.skipped_lines, 4);
    }

    #[test]
    fn limit_keeps_newest_and_reports_truncation() {
        let dir = tempfile::tempdir().unwrap();
        let lines: Vec<String> = (0..1_000)
            .map(|i| line("2026-10-15T10:00:00Z", "info", "a", &format!("m{i}"), None))
            .collect();
        write(dir.path(), "infamous.2026-10-15.jsonl", &lines);
        let result = FileLogStore.query(dir.path(), &LogQuery { limit: 3, ..LogQuery::recent() }).unwrap();
        let messages: Vec<_> = result.records.iter().map(|r| r.message.as_str()).collect();
        assert_eq!(messages, ["m997", "m998", "m999"]);
        assert!(result.truncated);
    }

    #[test]
    fn missing_directory_is_an_empty_result() {
        let result = FileLogStore.query(Path::new("/definitely/not/here"), &LogQuery::recent()).unwrap();
        assert!(result.records.is_empty());
        assert!(!result.truncated);
    }
}
```

Add `mod store;` and `pub use store::FileLogStore;` to `lib.rs`.

`crates/adapters/logging/tests/roundtrip.rs`:

```rust
//! Lines written by the logging layer are read back by the store.

use infamous_adapter_logging::{FileLogStore, LoggingConfig, StaticFields, build};
use infamous_application::{LogQuery, LogSettings, LogStore};

#[test]
fn written_lines_are_queryable_by_command_id() {
    let dir = tempfile::tempdir().unwrap();
    let config = LoggingConfig::new(LogSettings::with_directory(dir.path().to_path_buf()), StaticFields::new("s", "0.0.0"));
    let (dispatch, runtime) = build(&config).unwrap();
    tracing::dispatcher::with_default(&dispatch, || {
        for id in [1_u64, 2] {
            let span = tracing::info_span!("command", command.id = id, command.kind = "GetLogSettings");
            let _entered = span.enter();
            tracing::info!(outcome = "ok", "command finished");
        }
    });
    runtime.shutdown();
    let query = LogQuery { command_id: Some(2), ..LogQuery::recent() };
    let result = FileLogStore.query(dir.path(), &query).unwrap();
    assert_eq!(result.records.len(), 1);
    assert_eq!(result.records[0].message, "command finished");
    assert_eq!(result.records[0].fields.get("command.kind").map(String::as_str), Some("GetLogSettings"));
    assert_eq!(result.skipped_lines, 0);
}
```

Add to `crates/adapters/logging/Cargo.toml` `[dev-dependencies]`: `tracing.workspace = true` is
already a normal dependency, so nothing else is needed.

- [ ] **Step 2: Run the tests to verify they fail**

Run: `cargo test -p infamous-adapter-logging`
Expected: FAIL to compile (`FileLogStore` not found).

- [ ] **Step 3: Implement `store.rs` above its tests**

```rust
//! Reads JSON Lines log files back into `LogRecord`s (the `LogStore` port).

use std::collections::{BTreeMap, VecDeque};
use std::fs::File;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};

use infamous_application::{LogLevel, LogQuery, LogQueryResult, LogRecord, LogStore, PortError};
use serde_json::{Map, Value};
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

use crate::{FILE_PREFIX, FILE_SUFFIX};

/// Fields mapped to `LogRecord` members instead of `fields`.
const KNOWN_FIELDS: [&str; 5] = ["timestamp", "level", "target", "message", "command.id"];

/// `LogStore` over the daily log files written by this adapter.
#[derive(Debug, Clone, Copy, Default)]
pub struct FileLogStore;

impl LogStore for FileLogStore {
    fn query(&self, directory: &Path, query: &LogQuery) -> Result<LogQueryResult, PortError> {
        let mut window: VecDeque<LogRecord> = VecDeque::new();
        let mut matched = 0_usize;
        let mut skipped = 0_usize;
        for path in log_files(directory)? {
            let file = File::open(&path).map_err(|e| PortError(format!("cannot read {}: {e}", path.display())))?;
            for line in BufReader::new(file).lines() {
                let Ok(line) = line else {
                    skipped += 1;
                    continue;
                };
                if line.trim().is_empty() {
                    continue;
                }
                let Some(record) = parse_record(&line) else {
                    skipped += 1;
                    continue;
                };
                if query.matches(&record) {
                    matched += 1;
                    if window.len() == query.limit {
                        window.pop_front();
                    }
                    window.push_back(record);
                }
            }
        }
        Ok(LogQueryResult { records: window.into(), skipped_lines: skipped, truncated: matched > query.limit })
    }
}

fn log_files(directory: &Path) -> Result<Vec<PathBuf>, PortError> {
    let entries = match std::fs::read_dir(directory) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(PortError(format!("cannot list {}: {e}", directory.display()))),
    };
    let prefix = format!("{FILE_PREFIX}.");
    let suffix = format!(".{FILE_SUFFIX}");
    let mut files: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with(&prefix) && n.ends_with(&suffix))
        })
        .collect();
    files.sort();
    Ok(files)
}

fn parse_record(line: &str) -> Option<LogRecord> {
    let object: Map<String, Value> = serde_json::from_str(line).ok()?;
    let timestamp = OffsetDateTime::parse(object.get("timestamp")?.as_str()?, &Rfc3339).ok()?;
    let timestamp_unix_ms = i64::try_from(timestamp.unix_timestamp_nanos() / 1_000_000).ok()?;
    let level = LogLevel::parse(object.get("level")?.as_str()?)?;
    let target = object.get("target")?.as_str()?.to_owned();
    let message = object.get("message").and_then(Value::as_str).unwrap_or_default().to_owned();
    let command_id = object.get("command.id").and_then(Value::as_u64);
    let fields: BTreeMap<String, String> = object
        .iter()
        .filter(|(key, _)| !KNOWN_FIELDS.contains(&key.as_str()))
        .map(|(key, value)| (key.clone(), value.as_str().map_or_else(|| value.to_string(), str::to_owned)))
        .collect();
    Some(LogRecord { timestamp_unix_ms, level, target, message, command_id, fields })
}
```

- [ ] **Step 4: Run the tests to verify they pass**

Run: `cargo test -p infamous-adapter-logging`
Expected: PASS (14 unit tests + 1 integration test).

- [ ] **Step 5: Lint and commit**

Run: `cargo clippy --workspace --all-targets --all-features -- -D warnings && cargo fmt --all --check`
Expected: clean.

```bash
git add crates/adapters/logging/
git commit -m "feat(logging): add FileLogStore answering log queries from the JSON Lines files"
```

---

### Task 9: Opt-in OTLP export and the metrics adapter

**Files:**
- Create: `crates/adapters/logging/src/telemetry.rs`, `crates/adapters/logging/src/metrics.rs`
- Modify: `crates/adapters/logging/src/lib.rs`, `crates/adapters/logging/Cargo.toml`,
  `Cargo.toml` (workspace deps)

**Interfaces:**
- Consumes: `build`, `LoggingConfig`, `LoggingRuntime` (Task 7); `Metrics`, `Outcome` (Task 4).
- Produces:
  - `TelemetrySettings { enabled: bool, endpoint: String, traces: bool, metrics: bool, logs: bool }`
    with `Default` = disabled, endpoint `http://localhost:4318`, all three signals true.
  - `LoggingConfig::with_telemetry(self, TelemetrySettings) -> LoggingConfig` and public field
    `telemetry: TelemetrySettings`.
  - `LoggingRuntime::meter(&self) -> opentelemetry::metrics::Meter`.
  - `LoggingRuntime::shutdown(&self)` now also flushes and shuts down the OTel providers.
  - `OtelMetrics::new(meter: Meter) -> OtelMetrics`, implements `Metrics`: counter
    `command.count`, histogram `command.duration` (seconds), attributes `command.kind`,
    `outcome`.

- [ ] **Step 1: Add the dependencies**

Root `Cargo.toml` `[workspace.dependencies]` — add these, then align versions:

```toml
opentelemetry = { version = "*", features = ["trace", "metrics", "logs"] }
opentelemetry_sdk = { version = "*", features = ["trace", "metrics", "logs"] }
opentelemetry-otlp = { version = "*", default-features = false, features = ["http-proto", "reqwest-blocking-client", "trace", "metrics", "logs"] }
tracing-opentelemetry = "*"
opentelemetry-appender-tracing = "*"
```

Then pin them: open the README of the newest `tracing-opentelemetry` release on crates.io, find
the `opentelemetry` version it supports, and replace each `*` with that exact minor version
(the four `opentelemetry*` crates share one version; `tracing-opentelemetry` has its own).
`cargo deny check` rejects wildcards, so every `*` must be gone before Step 6.

Add to `crates/adapters/logging/Cargo.toml` `[dependencies]`:

```toml
opentelemetry.workspace = true
opentelemetry_sdk.workspace = true
opentelemetry-otlp.workspace = true
tracing-opentelemetry.workspace = true
opentelemetry-appender-tracing.workspace = true
```

and to `[dev-dependencies]`:

```toml
opentelemetry_sdk = { workspace = true, features = ["testing"] }
```

- [ ] **Step 2: Write the failing tests**

`crates/adapters/logging/src/metrics.rs` (tests only for now):

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use infamous_application::{Metrics, Outcome};
    use opentelemetry::metrics::MeterProvider;
    use opentelemetry_sdk::metrics::{InMemoryMetricExporter, PeriodicReader, SdkMeterProvider};
    use std::time::Duration;

    #[test]
    fn records_command_count_and_duration() {
        let exporter = InMemoryMetricExporter::default();
        let provider = SdkMeterProvider::builder()
            .with_reader(PeriodicReader::builder(exporter.clone()).build())
            .build();
        let metrics = OtelMetrics::new(provider.meter("test"));
        metrics.record_command("GetLogSettings", Outcome::Ok, Duration::from_millis(5));
        provider.force_flush().unwrap();
        let names: Vec<String> = exporter
            .get_finished_metrics()
            .unwrap()
            .iter()
            .flat_map(|rm| rm.scope_metrics())
            .flat_map(|sm| sm.metrics())
            .map(|m| m.name().to_owned())
            .collect();
        assert!(names.contains(&"command.count".to_owned()), "{names:?}");
        assert!(names.contains(&"command.duration".to_owned()), "{names:?}");
    }
}
```

`crates/adapters/logging/src/telemetry.rs` (tests only for now):

```rust
#[cfg(test)]
mod tests {
    use crate::{LoggingConfig, StaticFields, TelemetrySettings, build};
    use infamous_application::LogSettings;
    use std::time::{Duration, Instant};

    fn config(dir: &std::path::Path, telemetry: TelemetrySettings) -> LoggingConfig {
        LoggingConfig::new(LogSettings::with_directory(dir.to_path_buf()), StaticFields::new("s", "0.0.0"))
            .with_telemetry(telemetry)
    }

    #[test]
    fn telemetry_is_off_by_default() {
        let t = TelemetrySettings::default();
        assert!(!t.enabled);
        assert_eq!(t.endpoint, "http://localhost:4318");
        assert!(t.traces && t.metrics && t.logs);
    }

    #[test]
    fn disabled_telemetry_still_provides_a_working_meter() {
        let dir = tempfile::tempdir().unwrap();
        let (_dispatch, runtime) = build(&config(dir.path(), TelemetrySettings::default())).unwrap();
        runtime.meter().u64_counter("probe").build().add(1, &[]);
        runtime.shutdown();
    }

    #[test]
    fn unreachable_collector_does_not_block_shutdown() {
        let dir = tempfile::tempdir().unwrap();
        let telemetry = TelemetrySettings {
            enabled: true,
            endpoint: "http://127.0.0.1:9".into(),
            ..TelemetrySettings::default()
        };
        let (dispatch, runtime) = build(&config(dir.path(), telemetry)).unwrap();
        let started = Instant::now();
        tracing::dispatcher::with_default(&dispatch, || {
            let span = tracing::info_span!("command", command.id = 1_u64);
            let _e = span.enter();
            tracing::info!("exported nowhere");
        });
        runtime.shutdown();
        assert!(started.elapsed() < Duration::from_secs(10), "took {:?}", started.elapsed());
    }
}
```

Add `mod metrics; mod telemetry;` and `pub use metrics::OtelMetrics; pub use telemetry::TelemetrySettings;`
to `lib.rs`.

- [ ] **Step 3: Run the tests to verify they fail**

Run: `cargo test -p infamous-adapter-logging`
Expected: FAIL to compile (`OtelMetrics`, `TelemetrySettings`, `with_telemetry`, `meter` not found).

- [ ] **Step 4: Implement `metrics.rs` and `telemetry.rs`**

`metrics.rs`, above its tests:

```rust
//! `Metrics` port implemented with OpenTelemetry instruments (spec section 3.3).

use std::time::Duration;

use infamous_application::{Metrics, Outcome};
use opentelemetry::KeyValue;
use opentelemetry::metrics::{Counter, Histogram, Meter};

/// Records command metrics as `command.count` and `command.duration` (seconds).
#[derive(Clone)]
pub struct OtelMetrics {
    count: Counter<u64>,
    duration: Histogram<f64>,
}

impl OtelMetrics {
    /// Instruments created from `meter`.
    pub fn new(meter: Meter) -> Self {
        Self {
            count: meter.u64_counter("command.count").with_description("Executed commands").build(),
            duration: meter
                .f64_histogram("command.duration")
                .with_unit("s")
                .with_description("Command execution time")
                .build(),
        }
    }
}

impl Metrics for OtelMetrics {
    fn record_command(&self, kind: &'static str, outcome: Outcome, duration: Duration) {
        let attributes = [KeyValue::new("command.kind", kind), KeyValue::new("outcome", outcome.as_str())];
        self.count.add(1, &attributes);
        self.duration.record(duration.as_secs_f64(), &attributes);
    }
}
```

`telemetry.rs`, above its tests:

```rust
//! Opt-in OTLP export of traces, metrics and logs (spec section 3.3). Off by default; nothing
//! leaves the machine unless `TelemetrySettings::enabled` is true.

use opentelemetry::trace::TracerProvider as _;
use opentelemetry_otlp::{LogExporter, MetricExporter, SpanExporter, WithExportConfig};
use opentelemetry_sdk::Resource;
use opentelemetry_sdk::logs::SdkLoggerProvider;
use opentelemetry_sdk::metrics::{PeriodicReader, SdkMeterProvider};
use opentelemetry_sdk::trace::SdkTracerProvider;

/// OTLP export configuration, applied at startup.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TelemetrySettings {
    /// Master switch; default off.
    pub enabled: bool,
    /// OTLP/HTTP base endpoint, e.g. `http://localhost:4318`.
    pub endpoint: String,
    /// Export traces.
    pub traces: bool,
    /// Export metrics.
    pub metrics: bool,
    /// Export logs.
    pub logs: bool,
}

impl Default for TelemetrySettings {
    fn default() -> Self {
        Self { enabled: false, endpoint: "http://localhost:4318".into(), traces: true, metrics: true, logs: true }
    }
}

/// The OTel providers of one process.
pub(crate) struct Providers {
    pub tracer: Option<SdkTracerProvider>,
    pub meter: SdkMeterProvider,
    pub logger: Option<SdkLoggerProvider>,
}

impl Providers {
    /// Creates providers; when disabled only a local, non-exporting meter provider exists.
    pub fn start(settings: &TelemetrySettings, service_version: &str) -> Result<Self, String> {
        let resource = Resource::builder()
            .with_service_name("infamous-audio")
            .with_attribute(opentelemetry::KeyValue::new("service.version", service_version.to_owned()))
            .build();
        if !settings.enabled {
            return Ok(Self { tracer: None, meter: SdkMeterProvider::builder().with_resource(resource).build(), logger: None });
        }
        let base = settings.endpoint.trim_end_matches('/');
        let tracer = if settings.traces {
            let exporter = SpanExporter::builder()
                .with_http()
                .with_endpoint(format!("{base}/v1/traces"))
                .build()
                .map_err(|e| e.to_string())?;
            Some(SdkTracerProvider::builder().with_resource(resource.clone()).with_batch_exporter(exporter).build())
        } else {
            None
        };
        let meter = if settings.metrics {
            let exporter = MetricExporter::builder()
                .with_http()
                .with_endpoint(format!("{base}/v1/metrics"))
                .build()
                .map_err(|e| e.to_string())?;
            SdkMeterProvider::builder()
                .with_resource(resource.clone())
                .with_reader(PeriodicReader::builder(exporter).build())
                .build()
        } else {
            SdkMeterProvider::builder().with_resource(resource.clone()).build()
        };
        let logger = if settings.logs {
            let exporter = LogExporter::builder()
                .with_http()
                .with_endpoint(format!("{base}/v1/logs"))
                .build()
                .map_err(|e| e.to_string())?;
            Some(SdkLoggerProvider::builder().with_resource(resource).with_batch_exporter(exporter).build())
        } else {
            None
        };
        Ok(Self { tracer, meter, logger })
    }

    /// Tracer for the `tracing-opentelemetry` layer, if traces are exported.
    pub fn tracer(&self) -> Option<opentelemetry_sdk::trace::Tracer> {
        self.tracer.as_ref().map(|p| p.tracer("infamous-audio"))
    }

    /// Flushes and stops every provider. Export errors are ignored: shutdown must not hang
    /// or fail because a collector is unreachable.
    pub fn shutdown(&self) {
        if let Some(tracer) = &self.tracer {
            let _ = tracer.shutdown();
        }
        let _ = self.meter.shutdown();
        if let Some(logger) = &self.logger {
            let _ = logger.shutdown();
        }
    }
}

/// True for targets of the telemetry stack itself; their events must not be exported, or
/// exporting would generate events that are exported again.
pub(crate) fn is_telemetry_internal(target: &str) -> bool {
    ["opentelemetry", "reqwest", "hyper", "h2", "tower"].iter().any(|p| target.starts_with(p))
}
```

If the compiler rejects a builder method (the OpenTelemetry crates rename builder methods
between minor versions), look up the equivalent in that version's docs.rs page; the required
behaviour stays as written: HTTP/protobuf exporters at `{endpoint}/v1/{traces,metrics,logs}`,
batch export, service name `infamous-audio`.

- [ ] **Step 5: Wire the providers into `build` and the runtime**

In `lib.rs`:

1. Add the field and builder to `LoggingConfig`:

```rust
/// Everything needed to start logging.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoggingConfig {
    /// Initial log settings.
    pub settings: LogSettings,
    /// Per-process fields.
    pub fields: StaticFields,
    /// OTLP export (default: disabled).
    pub telemetry: TelemetrySettings,
}

impl LoggingConfig {
    /// Configuration with OTLP export disabled.
    pub fn new(settings: LogSettings, fields: StaticFields) -> Self {
        Self { settings, fields, telemetry: TelemetrySettings::default() }
    }

    /// Replaces the OTLP export settings.
    #[must_use]
    pub fn with_telemetry(mut self, telemetry: TelemetrySettings) -> Self {
        self.telemetry = telemetry;
        self
    }
}
```

2. Add `Telemetry(String)` to `LoggingError`:

```rust
    /// The OTLP exporters could not be created.
    #[error("cannot start telemetry export: {0}")]
    Telemetry(String),
```

3. Add `providers: telemetry::Providers` to `Inner`, and replace `build`:

```rust
pub fn build(config: &LoggingConfig) -> Result<(tracing::Dispatch, LoggingRuntime), LoggingError> {
    use tracing_subscriber::Layer as _;
    config.settings.validate()?;
    let filter = EnvFilter::try_new(directives(&config.settings)).map_err(|e| LoggingError::Filter(e.to_string()))?;
    let (filter_layer, filter_handle) = reload::Layer::new(filter);
    let (writer, status) = SwitchableWriter::open(&config.settings.directory, config.settings.retention_days);
    let providers = telemetry::Providers::start(&config.telemetry, &config.fields.service_version)
        .map_err(LoggingError::Telemetry)?;
    let trace_layer = providers.tracer().map(|tracer| tracing_opentelemetry::layer().with_tracer(tracer));
    let log_layer = providers.logger.as_ref().map(|logger| {
        opentelemetry_appender_tracing::layer::OpenTelemetryTracingBridge::new(logger)
            .with_filter(tracing_subscriber::filter::filter_fn(|meta| !telemetry::is_telemetry_internal(meta.target())))
    });
    let subscriber = Registry::default()
        .with(filter_layer)
        .with(JsonLinesLayer::new(writer.clone(), config.fields.to_map()))
        .with(trace_layer)
        .with(log_layer);
    let runtime = LoggingRuntime {
        inner: Arc::new(Inner {
            settings: Mutex::new(config.settings.clone()),
            filter: filter_handle,
            writer,
            status: Mutex::new(status),
            providers,
        }),
    };
    Ok((tracing::Dispatch::new(subscriber), runtime))
}
```

4. Extend `LoggingRuntime`:

```rust
    /// Meter for application metrics; exports only when OTLP metrics are enabled.
    pub fn meter(&self) -> opentelemetry::metrics::Meter {
        use opentelemetry::metrics::MeterProvider as _;
        self.inner.providers.meter.meter("infamous-audio")
    }

    /// Flushes and closes the log file and stops telemetry export. Call before exit.
    pub fn shutdown(&self) {
        self.inner.providers.shutdown();
        self.inner.writer.close();
    }
```

(replacing the earlier `shutdown`).

- [ ] **Step 6: Run all tests and the policy checks**

Run: `cargo test -p infamous-adapter-logging && cargo clippy --workspace --all-targets --all-features -- -D warnings && cargo deny check`
Expected: PASS (all earlier tests plus 4 new), clippy clean, cargo-deny ok. If cargo-deny
reports a licence not on the allow list for an OpenTelemetry transitive dependency, stop and
report it; do not add copyleft licences to `deny.toml`.

- [ ] **Step 7: Commit**

```bash
git add Cargo.toml Cargo.lock crates/adapters/logging/
git commit -m "feat(logging): add opt-in OTLP export and OpenTelemetry metrics adapter"
```

---

### Task 10: The `infamous-audio` CLI — first composition root, end to end

**Files:**
- Create: `apps/cli/Cargo.toml`, `apps/cli/src/main.rs`, `apps/cli/src/render.rs`,
  `apps/cli/tests/cli.rs`
- Modify: `Cargo.toml` (member, workspace deps `anyhow`, `clap`, `dirs`)

**Interfaces:**
- Consumes: `Application`, `Pipeline`, `DiagnosticsHandler`, `TracingMiddleware`,
  `MetricsMiddleware`, `Command`, `Event`, `LogQuery`, `LogSettings`, `LogLevel`, `Clock`
  (Tasks 4–6); `build`, `LoggingConfig`, `StaticFields`, `TelemetrySettings`, `FileLogStore`,
  `OtelMetrics`, `LoggingRuntime` (Tasks 7–9).
- Produces: binary `infamous-audio` with
  `infamous-audio [--log-dir DIR] [--log-level LEVEL] [--otel-endpoint URL] logs query [--since-minutes N] [--level L] [--target T] [--text S] [--command-id N] [--limit N] [--json]`
  and `infamous-audio [...] logs settings`. Exit 0 on success, 1 on error (message on stderr).
  `render::human(&LogRecord) -> String`, `render::json(&LogRecord) -> String`,
  `default_log_dir() -> anyhow::Result<PathBuf>`.

- [ ] **Step 1: Register the crate**

Add `"apps/cli"` to `members`; add to `[workspace.dependencies]`:

```toml
anyhow = "1"
clap = { version = "4", features = ["derive"] }
dirs = "6"
```

`apps/cli/Cargo.toml`:

```toml
[package]
name = "infamous-cli"
description = "Command line interface of the Rust rewrite (composition root)."
version.workspace = true
edition.workspace = true
rust-version.workspace = true
license.workspace = true
publish.workspace = true

[[bin]]
name = "infamous-audio"
path = "src/main.rs"

[dependencies]
anyhow.workspace = true
clap.workspace = true
dirs.workspace = true
infamous-adapter-logging.workspace = true
infamous-application.workspace = true
serde_json.workspace = true
time.workspace = true
tracing.workspace = true
uuid.workspace = true

[dev-dependencies]
serde_json.workspace = true
tempfile.workspace = true

[lints]
workspace = true
```

- [ ] **Step 2: Write the failing tests**

`apps/cli/tests/cli.rs`:

```rust
//! End-to-end tests of the `infamous-audio` binary.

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
    assert!(first.status.success(), "{}", String::from_utf8_lossy(&first.stderr));
    let second = infamous_audio(dir.path(), &["logs", "query", "--json"]);
    assert!(second.status.success(), "{}", String::from_utf8_lossy(&second.stderr));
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
```

`apps/cli/src/render.rs` (tests only for now):

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use infamous_application::{LogLevel, LogRecord};
    use std::collections::BTreeMap;

    fn record() -> LogRecord {
        let mut fields = BTreeMap::new();
        fields.insert("command.kind".to_owned(), "QueryLogs".to_owned());
        LogRecord {
            timestamp_unix_ms: 1_760_522_400_000,
            level: LogLevel::Warn,
            target: "infamous_application".into(),
            message: "command failed".into(),
            command_id: Some(3),
            fields,
        }
    }

    #[test]
    fn human_line_shows_time_level_target_message_and_command() {
        assert_eq!(
            human(&record()),
            "2025-10-15T10:00:00Z warn  infamous_application: command failed [command 3] command.kind=QueryLogs"
        );
    }

    #[test]
    fn json_line_round_trips_the_record() {
        let value: serde_json::Value = serde_json::from_str(&json(&record())).unwrap();
        assert_eq!(value["level"], "warn");
        assert_eq!(value["command_id"], 3);
        assert_eq!(value["fields"]["command.kind"], "QueryLogs");
    }
}
```

- [ ] **Step 3: Run the tests to verify they fail**

Run: `cargo test -p infamous-cli`
Expected: FAIL to compile (no `main.rs`, `human`, `json`).

- [ ] **Step 4: Implement `render.rs` above its tests**

```rust
//! Terminal output of log records.

use infamous_application::LogRecord;
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

/// RFC 3339 time of a record, or the raw milliseconds if out of range.
fn timestamp(record: &LogRecord) -> String {
    OffsetDateTime::from_unix_timestamp_nanos(i128::from(record.timestamp_unix_ms) * 1_000_000)
        .ok()
        .and_then(|t| t.format(&Rfc3339).ok())
        .unwrap_or_else(|| record.timestamp_unix_ms.to_string())
}

/// One readable line per record.
pub fn human(record: &LogRecord) -> String {
    let mut line = format!("{} {:<5} {}: {}", timestamp(record), record.level, record.target, record.message);
    if let Some(id) = record.command_id {
        line.push_str(&format!(" [command {id}]"));
    }
    for (key, value) in &record.fields {
        line.push_str(&format!(" {key}={value}"));
    }
    line
}

/// One JSON object per record, for scripts and AI tools.
pub fn json(record: &LogRecord) -> String {
    serde_json::json!({
        "timestamp": timestamp(record),
        "level": record.level.as_str(),
        "target": record.target,
        "message": record.message,
        "command_id": record.command_id,
        "fields": record.fields,
    })
    .to_string()
}
```

Note: `1_760_522_400_000` ms is `2025-10-15T10:00:00Z`; the expected string in the test uses
that value.

- [ ] **Step 5: Implement `main.rs`**

```rust
//! `infamous-audio`: command line interface of the Rust rewrite and its first composition root.
//! It wires the logging adapter into the application and exposes the diagnostics commands.

// A command line tool prints its results.
#![allow(clippy::print_stdout)]

mod render;

use std::path::PathBuf;
use std::process::ExitCode;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use anyhow::{Context, bail};
use clap::{Args, Parser, Subcommand};
use infamous_adapter_logging::{FileLogStore, LoggingConfig, OtelMetrics, StaticFields, TelemetrySettings, build};
use infamous_application::{
    Application, Clock, Command, DiagnosticsHandler, Event, LogLevel, LogQuery, LogSettings, MetricsMiddleware,
    Pipeline, TracingMiddleware,
};

#[derive(Parser)]
#[command(name = "infamous-audio", version, about = "infamous-audio (Rust)")]
struct Cli {
    /// Log directory (absolute). Default: the platform log directory.
    #[arg(long, global = true)]
    log_dir: Option<PathBuf>,
    /// Minimum log level: trace, debug, info, warn, error.
    #[arg(long, global = true, value_parser = parse_level)]
    log_level: Option<LogLevel>,
    /// Export traces, metrics and logs over OTLP/HTTP to this endpoint.
    #[arg(long, global = true)]
    otel_endpoint: Option<String>,
    #[command(subcommand)]
    command: TopLevel,
}

#[derive(Subcommand)]
enum TopLevel {
    /// Inspect logs and log settings.
    #[command(subcommand)]
    Logs(LogsCommand),
}

#[derive(Subcommand)]
enum LogsCommand {
    /// Show stored log records, oldest first.
    Query(QueryArgs),
    /// Show the effective log settings.
    Settings,
}

#[derive(Args)]
struct QueryArgs {
    /// Only records from the last N minutes.
    #[arg(long)]
    since_minutes: Option<u64>,
    /// Only records at or above this level.
    #[arg(long, value_parser = parse_level)]
    level: Option<LogLevel>,
    /// Only records whose target starts with this prefix.
    #[arg(long)]
    target: Option<String>,
    /// Only records whose message contains this text.
    #[arg(long)]
    text: Option<String>,
    /// Only records of this command id.
    #[arg(long)]
    command_id: Option<u64>,
    /// Maximum number of records (newest win).
    #[arg(long, default_value_t = LogQuery::DEFAULT_LIMIT)]
    limit: usize,
    /// One JSON object per line.
    #[arg(long)]
    json: bool,
}

fn parse_level(text: &str) -> Result<LogLevel, String> {
    LogLevel::parse(text).ok_or_else(|| format!("unknown level {text:?}"))
}

/// Wall-clock based monotonic clock for metrics.
struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> Instant {
        Instant::now()
    }
}

/// Platform log directory from the spec (section 3).
fn default_log_dir() -> anyhow::Result<PathBuf> {
    if cfg!(target_os = "macos") {
        let home = dirs::home_dir().context("cannot determine the home directory")?;
        return Ok(home.join("Library/Logs/infamous-audio"));
    }
    let state = dirs::state_dir().context("cannot determine the state directory (XDG_STATE_HOME)")?;
    Ok(state.join("infamous-audio/logs"))
}

fn main() -> ExitCode {
    match run(Cli::parse()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("error: {error:#}");
            ExitCode::FAILURE
        }
    }
}

fn run(cli: Cli) -> anyhow::Result<()> {
    let directory = match cli.log_dir {
        Some(dir) => dir,
        None => default_log_dir()?,
    };
    let mut settings = LogSettings::with_directory(directory);
    if let Some(level) = cli.log_level {
        settings.level = level;
    }
    let telemetry = match cli.otel_endpoint {
        Some(endpoint) => TelemetrySettings { enabled: true, endpoint, ..TelemetrySettings::default() },
        None => TelemetrySettings::default(),
    };
    let fields = StaticFields::new(uuid::Uuid::new_v4().to_string(), env!("CARGO_PKG_VERSION"));
    let config = LoggingConfig::new(settings, fields).with_telemetry(telemetry);
    let (dispatch, runtime) = build(&config)?;
    tracing::dispatcher::set_global_default(dispatch).context("cannot install the logger")?;

    let pipeline = Pipeline::new(DiagnosticsHandler::new(runtime.clone(), FileLogStore))
        .with(TracingMiddleware)
        .with(MetricsMiddleware::new(OtelMetrics::new(runtime.meter()), SystemClock));
    let mut app = Application::new(pipeline);
    let result = match cli.command {
        TopLevel::Logs(LogsCommand::Query(args)) => query(&mut app, args),
        TopLevel::Logs(LogsCommand::Settings) => show_settings(&mut app),
    };
    runtime.shutdown();
    result
}

fn query(app: &mut Application, args: QueryArgs) -> anyhow::Result<()> {
    let since_unix_ms = match args.since_minutes {
        Some(minutes) => {
            let now = SystemTime::now().duration_since(UNIX_EPOCH).context("system clock before 1970")?;
            let now_ms = i64::try_from(now.as_millis()).context("system clock out of range")?;
            let minutes_ms = i64::try_from(minutes.saturating_mul(60_000)).context("--since-minutes too large")?;
            Some(now_ms.saturating_sub(minutes_ms))
        }
        None => None,
    };
    let query = LogQuery {
        since_unix_ms,
        min_level: args.level,
        target_prefix: args.target,
        text: args.text,
        command_id: args.command_id,
        limit: args.limit,
    };
    for event in app.execute(Command::QueryLogs(query))? {
        if let Event::LogsQueried(result) = event {
            for record in &result.records {
                println!("{}", if args.json { render::json(record) } else { render::human(record) });
            }
            if result.skipped_lines > 0 {
                eprintln!("note: skipped {} unreadable log lines", result.skipped_lines);
            }
            if result.truncated {
                eprintln!("note: more records matched; raise --limit to see older ones");
            }
        }
    }
    Ok(())
}

fn show_settings(app: &mut Application) -> anyhow::Result<()> {
    for event in app.execute(Command::GetLogSettings)? {
        if let Event::LogSettingsReported(s) = event {
            println!("enabled: {}", s.enabled);
            println!("level: {}", s.level);
            for (module, level) in &s.module_levels {
                println!("module {module}: {level}");
            }
            println!("directory: {}", s.directory.display());
            println!("retention_days: {}", s.retention_days);
            return Ok(());
        }
    }
    bail!("the application reported no settings")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_log_dir_follows_the_platform_convention() {
        let dir = default_log_dir().unwrap();
        if cfg!(target_os = "macos") {
            assert!(dir.ends_with("Library/Logs/infamous-audio"), "{}", dir.display());
        } else {
            assert!(dir.ends_with("infamous-audio/logs"), "{}", dir.display());
        }
    }
}
```

`--log-dir relative/logs` fails in `build` (`LoggingError::InvalidSettings`, message contains
"absolute"), which `main` prints and maps to exit code 1.

- [ ] **Step 6: Run the tests to verify they pass**

Run: `cargo test -p infamous-cli`
Expected: PASS (2 render tests, 1 default-dir test, 4 end-to-end tests).

- [ ] **Step 7: Try it by hand**

Run: `cargo run -q -p infamous-cli -- --log-dir /tmp/infamous-logs logs settings && cargo run -q -p infamous-cli -- --log-dir /tmp/infamous-logs logs query`
Expected: the settings, then at least one line like
`… info  infamous_application::middleware: command finished [command 1] command.kind=GetLogSettings …`.

- [ ] **Step 8: Full workspace checks and commit**

Run: `cargo clippy --workspace --all-targets --all-features -- -D warnings && cargo fmt --all --check && cargo test --workspace --all-features && cargo xtask arch-check && cargo deny check`
Expected: all clean.

```bash
git add Cargo.toml Cargo.lock apps/cli/
git commit -m "feat(cli): add infamous-audio CLI as first composition root with logs query and settings"
```

---

### Task 11: CI on Linux and macOS, hooks, mise tasks, dev observability stack, docs

**Files:**
- Modify: `.github/workflows/ci.yml`, `.pre-commit-config.yaml`, `mise.toml`, `pyproject.toml`,
  `ARCHITECTURE.md`
- Create: `dev/observability/compose.yaml`

**Interfaces:**
- Consumes: every command from Tasks 1–10.
- Produces: PR jobs `rust` (matrix `ubuntu-latest`, `macos-latest`) and `rust-deny`; mise
  tasks `rs-check`, `rs-test`, `observability-up`, `observability-down`; pre-commit hooks
  `cargo-fmt`, `cargo-arch-check` (pre-commit) and `cargo-clippy` (pre-push).

- [ ] **Step 1: Add the CI jobs**

Append to `jobs:` in `.github/workflows/ci.yml`:

```yaml
  rust:
    if: github.event_name == 'pull_request'
    strategy:
      fail-fast: false
      matrix:
        os: [ubuntu-latest, macos-latest]
    runs-on: ${{ matrix.os }}
    timeout-minutes: 30
    permissions:
      contents: read

    steps:
      - uses: actions/checkout@v4

      - uses: jdx/mise-action@v2
        with:
          install_args: rust

      - uses: Swatinem/rust-cache@v2

      - name: Format
        run: cargo fmt --all --check

      - name: Clippy
        run: cargo clippy --workspace --all-targets --all-features -- -D warnings

      - name: Test
        run: cargo test --workspace --all-features

      - name: Architecture rules
        run: cargo xtask arch-check

  rust-deny:
    if: github.event_name == 'pull_request'
    runs-on: ubuntu-latest
    timeout-minutes: 10
    permissions:
      contents: read

    steps:
      - uses: actions/checkout@v4

      - uses: EmbarkStudios/cargo-deny-action@v2
        with:
          command: check
```

- [ ] **Step 2: Add the pre-commit hooks**

Append to `repos:` in `.pre-commit-config.yaml`:

```yaml
  # --- Rust workspace ---
  - repo: local
    hooks:
      - id: cargo-fmt
        name: cargo fmt --check
        entry: cargo fmt --all --check
        language: system
        types: [rust]
        pass_filenames: false
      - id: cargo-arch-check
        name: cargo xtask arch-check
        entry: cargo xtask arch-check
        language: system
        files: (^|/)Cargo\.toml$
        pass_filenames: false
      - id: cargo-clippy
        name: cargo clippy (pre-push)
        entry: cargo clippy --workspace --all-targets --all-features -- -D warnings
        language: system
        types: [rust]
        pass_filenames: false
        stages: [pre-push]
```

- [ ] **Step 3: Add mise tasks and the dev stack**

Append to `mise.toml`:

```toml
[tasks.rs-check]
description = "Rust workspace: format check, clippy, tests, architecture rules, licence policy"
run = [
    "cargo fmt --all --check",
    "cargo clippy --workspace --all-targets --all-features -- -D warnings",
    "cargo test --workspace --all-features",
    "cargo xtask arch-check",
    "cargo deny check",
]

[tasks.rs-test]
description = "Run the Rust workspace tests"
run = "cargo test --workspace --all-features"

[tasks.observability-up]
description = "Start Grafana, Tempo, Loki and Prometheus for OTLP export (UI: http://localhost:3000)"
run = "docker compose -f dev/observability/compose.yaml up -d"

[tasks.observability-down]
description = "Stop the local observability stack"
run = "docker compose -f dev/observability/compose.yaml down"
```

`dev/observability/compose.yaml`:

```yaml
# Local observability stack for development (spec section 3.3).
# Start: mise run observability-up; then run e.g.
#   cargo run -p infamous-cli -- --otel-endpoint http://localhost:4318 logs query
# Grafana: http://localhost:3000 (Tempo traces, Loki logs, Prometheus metrics).
services:
  lgtm:
    image: grafana/otel-lgtm:latest
    ports:
      - "3000:3000"   # Grafana
      - "4317:4317"   # OTLP gRPC
      - "4318:4318"   # OTLP HTTP
```

- [ ] **Step 4: Let commitizen bump the workspace version**

In `pyproject.toml`, under `[tool.commitizen]`, add:

```toml
version_files = ["Cargo.toml:^version ="]
```

Run: `uv run cz bump --dry-run --yes`
Expected: the dry run lists `Cargo.toml` among the files it would update.

- [ ] **Step 5: Document the Rust workspace**

Append to `ARCHITECTURE.md`:

````markdown
## Rust workspace (rewrite in progress)

The Rust rewrite lives in a Cargo workspace at the repo root and replaces the Python
implementation (hard rewrite; the last Python version is tag `v0.11.0`). Design: `docs/superpowers/specs/2026-10-15-rust-architecture-overview-design.md`.

| Crate | Layer | May depend on |
|---|---|---|
| `crates/domain` | domain | nothing of ours |
| `crates/dsp` | realtime DSP | nothing of ours |
| `crates/mir` | analysis | `dsp` |
| `crates/application` | use cases, commands, middleware, ports | `domain`, `dsp`, `mir` |
| `crates/adapters/*` | port implementations | `application`, `domain`, `dsp`, `mir` |
| `apps/*` | composition roots | everything |

`cargo xtask arch-check` enforces the table in CI; `cargo deny check` enforces the licence
policy (no GPL). `rust/audiofx` is outside the workspace until it is split into `dsp` and a
plugin.

Every action is a `Command` executed by `Application::execute` through a middleware chain
(`TracingMiddleware`, `MetricsMiddleware`). Logs are JSON Lines files with OpenTelemetry field
names:

```sh
infamous-audio logs query --level warn            # readable
infamous-audio logs query --command-id 12 --json  # for scripts and AI tools
infamous-audio logs settings
```

Default log directory: `~/.local/state/infamous-audio/logs` (Linux),
`~/Library/Logs/infamous-audio` (macOS). OTLP export is off unless `--otel-endpoint` is given;
`mise run observability-up` starts a local Grafana stack for it.

Checks: `mise run rs-check`.
````

- [ ] **Step 6: Verify everything locally**

Run: `mise run rs-check && uv run pre-commit run --all-files`
Expected: all checks pass; the Python hooks are unaffected.

- [ ] **Step 7: Commit and open the PR**

```bash
git add .github/workflows/ci.yml .pre-commit-config.yaml mise.toml pyproject.toml ARCHITECTURE.md dev/
git commit -m "ci(rust): run Rust checks on Linux and macOS and add hooks, tasks and docs"
git push -u origin feat/rust-workspace-foundation
gh pr create --fill --base main
```

Expected: the PR's `rust (ubuntu-latest)`, `rust (macos-latest)` and `rust-deny` jobs pass,
along with the existing Python jobs.

---

## Not in this plan (by design)

- Undo/redo and `Edit`s: the first undoable commands arrive with the app shell (sub-project 4).
- `SettingsRepository` (persisting log settings in `settings.toml`): sub-project 4.
- The diagnostics MCP server and `EngineHealth`: sub-project 4 (needs the engine from
  sub-project 1).
- Engine metrics (`audio.*`) and the lock-free audio-thread log queue: sub-project 1.
- `tracing-tracy` profiling feature: sub-project 1, where the audio callback exists.
- `JobRunner` decorator: with the job adapter (sub-project 4).
- Removing the Python implementation: a separate cleanup step (hard rewrite, spec D2); this plan
  neither depends on Python nor maintains it.

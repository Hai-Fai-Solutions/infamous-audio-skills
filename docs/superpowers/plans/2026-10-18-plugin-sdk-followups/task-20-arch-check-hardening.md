# Task 20 — M12: `arch-check` enforces "no plugin-format crates below the adapters" and catches lint-table drift

> Task 20 of the plugin SDK follow-ups plan. Read [`shared-constraints.md`](shared-constraints.md) first.
>
> **Depends on:** Task 0 · **Can run in parallel with:** everything outside `xtask/src/{arch,main,lints}.rs` (Task 11 edits `xtask/src/main.rs` and `package.rs`: merge `main.rs` carefully, different functions) · **Shared files (append conflicts possible):** `xtask/src/main.rs`
> **Gates sub-project 4:** no

**The gaps (review M12).**
1. `arch-check` is crate-level: it checks *path* dependencies against the layer table. "No `clack-*` or
   `nice-plug` in `units`/`domain`/`dsp`/`mir`/`application`" is true today only because nobody added one;
   a single `clack-host = "…"` line in `crates/application/Cargo.toml` passes the check.
2. `crates/adapters/engine/Cargo.toml` restates the whole workspace lint table by hand because Cargo
   cannot override one lint of an inherited table (the engine needs `unsafe_code = "deny"` where the
   workspace says `forbid`). When the root table gains a lint (say `unimplemented = "deny"`) the engine
   silently keeps the old set.

**The fix.**
- `arch::Crate` also records **all** dependency names; `check` reports `Violation::ForbiddenExternal` when a
  crate in the Units, Domain, Dsp, Mir or Application layer depends on a crate called `clack-*`,
  `nice-plug*` or `nih-plug*`. (`plugin-sdk` and the plugins legitimately use `nice-plug`; the adapters use
  `clack-*`.)
- New `xtask/src/lints.rs`, run by `arch-check`: every workspace member must either inherit the workspace
  lints (`[lints] workspace = true`) or restate a table equal to the workspace's, apart from the entries in an
  explicit allow-list (`crates/adapters/engine`: `rust.unsafe_code = "deny"`). It reports missing, extra and
  changed lints, an allow-listed override that is no longer set, and members with no lint table at all.
  Parsing is a small line scanner (no new dependency — `xtask` may not use a TOML crate here without a
  licence/policy detour, and the tables are flat).

**Files:**
- Modify: `xtask/src/arch.rs` (`Crate.dependencies`, `Violation::ForbiddenExternal`, `check`, `parse_metadata`, tests)
- Create: `xtask/src/lints.rs`
- Modify: `xtask/src/main.rs` (`mod lints;`, `run_arch_check`)

**Interfaces:**
- Consumes: `arch::{Workspace, Crate, Layer, load_workspace}`.
- Produces: `Crate.dependencies: Vec<String>` (public field; the one literal is in the test helper `krate` and `parse_metadata`); `Violation::ForbiddenExternal { krate: String, layer: Layer, dependency: String }`; `lints::{check(root: &Path, workspace: &Workspace) -> Result<Vec<String>, String>, check_manifest(dir: &str, manifest: &str, workspace_table: &BTreeMap<String, String>) -> Vec<String>}`.

- [ ] **Step 1: Write the failing tests**

`arch.rs` `mod tests`: extend the helper so existing tests keep compiling and add the new ones:

```rust
    fn krate(name: &str, dir: &str, deps: &[&str]) -> Crate {
        Crate {
            name: name.to_owned(),
            dir: PathBuf::from(dir),
            path_deps: deps.iter().map(|d| (*d).to_owned()).collect(),
            dependencies: deps.iter().map(|d| (*d).to_owned()).collect(),
        }
    }

    /// A crate with extra, non-path dependencies (crates.io names).
    fn krate_using(name: &str, dir: &str, external: &[&str]) -> Crate {
        Crate {
            dependencies: external.iter().map(|d| (*d).to_owned()).collect(),
            ..krate(name, dir, &[])
        }
    }

    /// Review finding M12: the layers below the adapters know no plugin format.
    #[test]
    fn plugin_format_crates_are_forbidden_below_the_adapters() {
        for (dir, layer) in [
            ("crates/units", Layer::Units),
            ("crates/domain", Layer::Domain),
            ("crates/dsp", Layer::Dsp),
            ("crates/mir", Layer::Mir),
            ("crates/application", Layer::Application),
        ] {
            for dependency in ["clack-host", "clack-extensions", "nice-plug", "nice-plug-core"] {
                let ws = Workspace {
                    crates: vec![krate_using("lower", dir, &["serde", dependency])],
                };
                assert_eq!(
                    check(&ws),
                    vec![Violation::ForbiddenExternal {
                        krate: "lower".to_owned(),
                        layer,
                        dependency: dependency.to_owned(),
                    }],
                    "{dir} depending on {dependency}"
                );
            }
        }
    }

    #[test]
    fn adapters_the_sdk_and_plugins_may_use_plugin_format_crates() {
        let ws = Workspace {
            crates: vec![
                krate_using("engine", "crates/adapters/engine", &["clack-host", "clack-extensions"]),
                krate_using("sdk", "crates/plugin-sdk", &["nice-plug"]),
                krate_using("plugin", "plugins/compressor", &["nice-plug"]),
            ],
        };
        assert_eq!(check(&ws), vec![]);
    }
```

and in `parses_cargo_metadata_keeping_only_path_dependencies` add
`assert_eq!(ws.crates[0].dependencies, vec!["infamous-dsp".to_owned(), "serde_json".to_owned()]);`.

`xtask/src/lints.rs` (create with only the tests; they fail to compile):

```rust
#[cfg(test)]
mod tests {
    use super::*;

    const WORKSPACE: &str = r#"
[workspace]
members = ["a"]

[workspace.lints.rust]
unsafe_code = "forbid"
missing_docs = "warn"

[workspace.lints.clippy]
all = { level = "deny", priority = -1 }
unwrap_used = "deny"
"#;

    fn workspace_table() -> BTreeMap<String, String> {
        lint_table(WORKSPACE, "workspace.lints")
    }

    #[test]
    fn the_workspace_table_is_read_as_flat_keys() {
        let table = workspace_table();
        assert_eq!(table["rust.unsafe_code"], "\"forbid\"");
        assert_eq!(table["clippy.all"], "{ level = \"deny\", priority = -1 }");
        assert_eq!(table.len(), 4);
    }

    #[test]
    fn inheriting_the_workspace_table_is_fine() {
        let manifest = "[package]\nname = \"a\"\n\n[lints]\nworkspace = true\n";
        assert!(check_manifest("crates/a", manifest, &workspace_table()).is_empty());
    }

    const ENGINE: &str = r#"
[lints.rust]
unsafe_code = "deny"
missing_docs = "warn"

[lints.clippy]
all = { level = "deny", priority = -1 }
unwrap_used = "deny"
"#;

    #[test]
    fn a_restated_table_is_fine_apart_from_the_listed_override() {
        assert!(check_manifest("crates/adapters/engine", ENGINE, &workspace_table()).is_empty());
    }

    #[test]
    fn the_same_override_in_another_crate_is_drift() {
        let problems = check_manifest("crates/adapters/other", ENGINE, &workspace_table());
        assert_eq!(problems.len(), 1, "{problems:?}");
        assert!(problems[0].contains("rust.unsafe_code"), "{problems:?}");
    }

    /// The case the check exists for: the root table gained a lint, the restated one did not.
    #[test]
    fn a_lint_added_to_the_workspace_but_not_to_the_restated_table_is_reported() {
        let grown = format!("{WORKSPACE}expect_used = \"deny\"\n");
        let problems = check_manifest("crates/adapters/engine", ENGINE, &lint_table(&grown, "workspace.lints"));
        assert_eq!(problems.len(), 1, "{problems:?}");
        assert!(problems[0].contains("clippy.expect_used") && problems[0].contains("missing"));
    }

    #[test]
    fn a_weakened_level_and_an_extra_lint_are_reported() {
        let weaker = ENGINE.replace("unwrap_used = \"deny\"", "unwrap_used = \"warn\"\ntodo = \"deny\"");
        let problems = check_manifest("crates/adapters/engine", &weaker, &workspace_table());
        assert_eq!(problems.len(), 2, "{problems:?}");
    }

    #[test]
    fn a_stale_allow_list_entry_is_reported() {
        // The engine stops deviating: the allow-list must shrink with it.
        let strict = ENGINE.replace("\"deny\"\nmissing_docs", "\"forbid\"\nmissing_docs");
        let problems = check_manifest("crates/adapters/engine", &strict, &workspace_table());
        assert_eq!(problems.len(), 1, "{problems:?}");
        assert!(problems[0].contains("allowed override"), "{problems:?}");
    }

    #[test]
    fn a_member_without_any_lint_table_is_reported() {
        let problems = check_manifest("crates/a", "[package]\nname = \"a\"\n", &workspace_table());
        assert_eq!(problems.len(), 1);
        assert!(problems[0].contains("no [lints] table"));
    }

    /// The real workspace, right now.
    #[test]
    fn the_real_workspace_has_no_lint_drift() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let workspace = crate::arch::load_workspace().unwrap();
        let problems = check(root, &workspace).unwrap();
        assert!(problems.is_empty(), "{problems:#?}");
    }
}
```

- [ ] **Step 2: Run to verify they fail**

Run: `cargo test -p xtask`
Expected: FAIL to compile (`no field dependencies`, `ForbiddenExternal`, `lint_table`/`check_manifest`
not found). Add `mod lints;` to `main.rs` only after the implementation exists.

- [ ] **Step 3: Implement the dependency rule**

`arch.rs`: add the field

```rust
    /// Names of every dependency, whatever its kind or source (crates.io, git or path).
    pub dependencies: Vec<String>,
```
`parse_metadata` fills it:

```rust
        let dependencies = package["dependencies"]
            .as_array()
            .map(|deps| {
                deps.iter()
                    .filter_map(|d| d["name"].as_str().map(str::to_owned))
                    .collect()
            })
            .unwrap_or_default();
```
(and `dependencies,` in the `Crate { … }` literal). New variant and display:

```rust
    /// A crate below the adapters depends on a plugin-format crate (`clack-*`, `nice-plug*`).
    ForbiddenExternal {
        /// Depending crate.
        krate: String,
        /// Its layer.
        layer: Layer,
        /// The dependency.
        dependency: String,
    },
```
```rust
            Self::ForbiddenExternal { krate, layer, dependency } => write!(
                f,
                "{krate} ({layer:?}) must not depend on {dependency}: plugin formats are the adapters' business"
            ),
```
and in `check`, inside the per-crate loop after the path-dependency loop:

```rust
        if knows_no_plugin_format(from_layer) {
            for dep in &krate.dependencies {
                if is_plugin_format_crate(dep) {
                    violations.push(Violation::ForbiddenExternal {
                        krate: krate.name.clone(),
                        layer: from_layer,
                        dependency: dep.clone(),
                    });
                }
            }
        }
```
with

```rust
/// The layers whose crates must stay free of plugin-format libraries.
fn knows_no_plugin_format(layer: Layer) -> bool {
    matches!(
        layer,
        Layer::Units | Layer::Domain | Layer::Dsp | Layer::Mir | Layer::Application
    )
}

/// CLAP host/plugin frameworks: `clack-*` (hosting) and `nice-plug*`/`nih-plug*` (plugins).
fn is_plugin_format_crate(name: &str) -> bool {
    name.starts_with("clack-")
        || name.starts_with("nice-plug")
        || name.starts_with("nih-plug")
}
```

- [ ] **Step 4: Implement the lint check**

Create the non-test part of `xtask/src/lints.rs` above the tests:

```rust
//! The lint tables must not drift apart (review finding M12).
//!
//! Cargo cannot override a single lint of an inherited table, so the engine crate restates the whole
//! workspace table to relax `unsafe_code` from `forbid` to `deny` (the CLAP host loads libraries).
//! This check compares every member's lints with the workspace's, so a lint added at the root cannot
//! be forgotten there.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use crate::arch::Workspace;

/// Deliberate deviations from the workspace lint table: (crate directory, `tool.lint`, value).
const ALLOWED_OVERRIDES: &[(&str, &str, &str)] =
    &[("crates/adapters/engine", "rust.unsafe_code", "\"deny\"")];

/// A lint table as flat `tool.lint` → raw value.
type Table = BTreeMap<String, String>;

/// The entries of `[<prefix>.rust]` and `[<prefix>.clippy]` in `manifest`.
fn lint_table(manifest: &str, prefix: &str) -> Table {
    let mut table = Table::new();
    let mut tool: Option<&str> = None;
    for raw in manifest.lines() {
        let line = raw.trim();
        if let Some(header) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            tool = header
                .strip_prefix(prefix)
                .and_then(|rest| rest.strip_prefix('.'))
                .filter(|name| matches!(*name, "rust" | "clippy"));
            continue;
        }
        let Some(tool) = tool else { continue };
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some((key, value)) = line.split_once('=') {
            let value = value.split(" #").next().unwrap_or(value).trim();
            table.insert(format!("{tool}.{}", key.trim()), value.to_owned());
        }
    }
    table
}

/// True when the manifest has `[lints]` with `workspace = true`.
fn inherits_workspace(manifest: &str) -> bool {
    let mut in_lints = false;
    for raw in manifest.lines() {
        let line = raw.trim();
        if line.starts_with('[') {
            in_lints = line == "[lints]";
        } else if in_lints && line.replace(' ', "") == "workspace=true" {
            return true;
        }
    }
    false
}

/// The problems of one member manifest (`dir` is its directory relative to the root).
pub fn check_manifest(dir: &str, manifest: &str, workspace_table: &Table) -> Vec<String> {
    if inherits_workspace(manifest) {
        return Vec::new();
    }
    let own = lint_table(manifest, "lints");
    if own.is_empty() {
        return vec![format!("{dir}: no [lints] table (use `workspace = true`)")];
    }
    let allowed: Vec<(&str, &str)> = ALLOWED_OVERRIDES
        .iter()
        .filter(|(crate_dir, _, _)| *crate_dir == dir)
        .map(|(_, key, value)| (*key, *value))
        .collect();
    let mut problems = Vec::new();
    for (key, want) in workspace_table {
        match own.get(key) {
            None => problems.push(format!(
                "{dir}: lint {key} is missing (the workspace sets {want})"
            )),
            Some(have) if have == want => {}
            Some(have) if allowed.iter().any(|(k, v)| k == key && v == have) => {}
            Some(have) => problems.push(format!(
                "{dir}: lint {key} is {have}, the workspace sets {want}"
            )),
        }
    }
    for key in own.keys() {
        if !workspace_table.contains_key(key) {
            problems.push(format!("{dir}: lint {key} is not in the workspace table"));
        }
    }
    for (key, value) in &allowed {
        if own.get(*key).map(String::as_str) != Some(*value) {
            problems.push(format!(
                "{dir}: the allowed override {key} = {value} is not set; remove it from ALLOWED_OVERRIDES"
            ));
        }
    }
    problems
}

/// Checks every workspace member against the root manifest's `[workspace.lints]`.
pub fn check(root: &Path, workspace: &Workspace) -> Result<Vec<String>, String> {
    let read = |path: &Path| {
        fs::read_to_string(path).map_err(|e| format!("cannot read {}: {e}", path.display()))
    };
    let table = lint_table(&read(&root.join("Cargo.toml"))?, "workspace.lints");
    if table.is_empty() {
        return Err("the root Cargo.toml has no [workspace.lints] table".to_owned());
    }
    let mut problems = Vec::new();
    for krate in &workspace.crates {
        let manifest = read(&root.join(&krate.dir).join("Cargo.toml"))?;
        problems.extend(check_manifest(&krate.dir.to_string_lossy(), &manifest, &table));
    }
    Ok(problems)
}
```
(the tests' `workspace_table()` returns `BTreeMap<String, String>` = `Table`; make `check_manifest`'s parameter
type `&BTreeMap<String, String>` if the alias is private.)

`main.rs`: `mod lints;`, and

```rust
fn run_arch_check() -> ExitCode {
    let workspace = match arch::load_workspace() {
        Ok(workspace) => workspace,
        Err(error) => {
            eprintln!("arch-check: {error}");
            return ExitCode::from(2);
        }
    };
    let mut problems: Vec<String> = arch::check(&workspace)
        .iter()
        .map(ToString::to_string)
        .collect();
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    match lints::check(&root, &workspace) {
        Ok(found) => problems.extend(found),
        Err(error) => {
            eprintln!("arch-check: {error}");
            return ExitCode::from(2);
        }
    }
    if problems.is_empty() {
        println!("arch-check: ok");
        ExitCode::SUCCESS
    } else {
        for problem in &problems {
            eprintln!("arch-check: {problem}");
        }
        ExitCode::FAILURE
    }
}
```

- [ ] **Step 5: Run to verify they pass, then prove they bite**

Run: `cargo test -p xtask && cargo xtask arch-check` — Expected: PASS, `arch-check: ok`.

Mutation checks (restore with `git checkout` afterwards):
1. add `clack-host = "0.2"` directly under the `[dependencies]` header of `crates/application/Cargo.toml`
   (not at the end of the file: that lands inside `[lints]`, the manifest stops parsing and cargo fails
   before arch-check runs) → `cargo xtask arch-check` must fail with
   `infamous-application (Application) must not depend on clack-host: plugin formats are the adapters' business`;
2. delete the `print_stdout = "deny"` line from `crates/adapters/engine/Cargo.toml` → it must report
   `lint clippy.print_stdout is missing (the workspace sets "deny")`.

- [ ] **Step 6: Gate and commit**

```bash
mise run rs-check
git add xtask
git commit -m "feat(xtask): enforce plugin-format-free layers and lint-table parity in arch-check"
```

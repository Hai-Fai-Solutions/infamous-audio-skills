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
        problems.extend(check_manifest(
            &krate.dir.to_string_lossy(),
            &manifest,
            &table,
        ));
    }
    Ok(problems)
}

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
        let problems = check_manifest(
            "crates/adapters/engine",
            ENGINE,
            &lint_table(&grown, "workspace.lints"),
        );
        assert_eq!(problems.len(), 1, "{problems:?}");
        assert!(problems[0].contains("clippy.expect_used") && problems[0].contains("missing"));
    }

    #[test]
    fn a_weakened_level_and_an_extra_lint_are_reported() {
        let weaker = ENGINE.replace(
            "unwrap_used = \"deny\"",
            "unwrap_used = \"warn\"\ntodo = \"deny\"",
        );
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

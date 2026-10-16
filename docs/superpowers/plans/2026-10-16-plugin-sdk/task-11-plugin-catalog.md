# Task 11 — The plugin vocabulary, the catalog and the enabled state

> This is Task 11 of the plugin SDK plan. Tasks run test-first, in order. Global constraints,
> design decisions, review focus and the file structure live in
> [`shared-constraints.md`](shared-constraints.md); the index and the orchestrator prompt are
> [`README.md`](README.md).

### Task 11: the plugin vocabulary, the catalog and the enabled state

**Files:**
- Create: `crates/domain/src/plugin.rs`, `crates/application/src/plugin_ports.rs`,
  `crates/adapters/plugins/src/state.rs`, `src/catalog.rs`,
  `crates/adapters/plugins/tests/catalog.rs`,
  `crates/adapters/plugins/tests/real_helper.rs`
- Modify: `crates/domain/src/lib.rs`, `crates/application/src/lib.rs`,
  `crates/adapters/plugins/src/lib.rs`

**Interfaces:**
- Consumes: Task 10's `PluginDirs`, `Manifest`, `hash_bundle` and its `BundleScanner` trait and
  `parse_report` — the catalog drives every scan through them; `infamous_application::PortError`
  (exists since sub-project 1); `thiserror` in `application` (already a dependency); `serde`
  (derive), `serde_json`, `tracing`; `tempfile` as a dev-dependency.
- Produces (`infamous_domain`): `PluginId(pub String)`; `EffectState(Arc<[u8]>)` with
  `EffectState::new(Vec<u8>)` and `as_bytes(&self) -> &[u8]`; `EffectKind::clap(&PluginId) ->
  EffectKind` producing the kind `clap:<plugin id>`; `EffectKind::plugin_id(&self) ->
  Option<PluginId>`.
- Produces (`infamous_application`): `PluginOrigin::{FirstParty, ThirdParty}`;
  `PluginStatus::{Available, Disabled, Enabled, Broken { reason }, NeedsConfirmation}`;
  `PluginInfo { id, name, vendor, version, description, features, origin, status }`;
  `PluginLocation { path, version }`; `LocateError::{NotInstalled, Disabled, Unusable}`;
  `trait PluginLocator: Send + Sync { fn locate(&self, &PluginId) -> Result<PluginLocation,
  LocateError> }`; `trait PluginCatalog: PluginLocator { list, rescan, install, uninstall,
  set_enabled }`.
- Produces (`infamous-adapter-plugins`):
  - `CatalogConfig { bundled_dir: PathBuf, dirs: PluginDirs, allow_third_party: bool }`;
    `FolderCatalog::open(config: CatalogConfig, scanner: Box<dyn BundleScanner>) -> Result<Self,
    PortError>`; `FolderCatalog::shutdown(&self)`; the `PluginCatalog` and `PluginLocator`
    implementations.
  - crate-private: `CatalogState { enabled, active, suspects: BTreeSet<String> }` with `load`,
    `save` and `recover_from_crash`.

**Read this before you start — the vocabulary.** This task owns the plugin vocabulary, and every
later task consumes it from here without ever recreating it: Tasks 12, 16, 17, 18 and 19 all use
these types. `crates/domain/src/plugin.rs` and `crates/application/src/plugin_ports.rs` are pure
value types and traits with no engine dependency, so they sit ahead of their first consumer — this
catalog. The layer rules allow it: domain depends on `units` only, and `plugin.rs` uses nothing but
`std` and `crate::stem::EffectKind`, and `application` may depend on `domain`. `EffectState` is
`Arc<[u8]>`: `EffectSlot` derives `PartialEq` and graphs are cloned and diffed on every `load`, so
states stay cheap to copy and compare. (`EffectSlot` itself gains its `state` field in Task 16;
nothing in this task needs it.) The `clap:` kind prefix written by `EffectKind::clap` is the seam
the resolver task hangs a plugin resolver on: kinds are plain strings, so the engine keeps
resolving built-ins from its registry and routes `clap:*` to the plugin host without domain ever
learning about CLAP. `PortError` is not created here: it already exists in
`crates/application/src/ports.rs`.

**Ordering — `tests/real_helper.rs`.** It builds two real artifacts: the helper binary
`infamous-plugin-scan` (Task 9) and the first-party `plugins/compressor` bundle (Task 7), so both
must be done before this task runs. It drives `FolderCatalog` through the real `ProcessScanner`,
which Task 12 adds, so the file is written here with the rest of the tests but joins the
compile-and-run surface in Task 12: the commands in Steps 3, 5 and 6 name the targets this task
creates (`--lib --test catalog`), and Task 12's full-crate run covers `real_helper`.

**Origins and the experimental gate (D6).** `PluginOrigin::FirstParty` covers the bundled folder
and the app-managed folder; `PluginOrigin::ThirdParty` covers the system folders. The
`allow_third_party` flag of `CatalogConfig` is the experimental setting: when it is off, the
third-party folders are not even scanned, so nothing from them appears in `list()`. When it is on,
those plugins are listed but can only ever be `Enabled` or `Disabled` — `install` and `uninstall`
refuse them, and `PluginLocator::locate` returns a path only for a plugin that is `Enabled`.
`Available`, `Disabled`, `Enabled`, `Broken { reason }` and `NeedsConfirmation` are exactly the
five states of `PluginStatus`.

**install, uninstall, enable, rescan.** `install` copies the bundle into the managed folder as
`<name>.partial`, hashes the copy against the bundled manifest, and renames it into place only if
the copy still matches; the installed folder's own manifest is rewritten through a temporary file.
`uninstall` removes the tree, drops the manifest entry and forgets the enabled flag. `set_enabled`
inserts or removes the id in the state file and clears the crash suspect when it enables.
`rescan` rebuilds the list from the folders. When two bundles claim the same CLAP id the first
entry wins, in the order installed, bundled, third-party; the duplicate is logged and dropped.

**The state file** (`state.rs`). `plugins-state.json` holds three sets: `enabled`, `active`
(third-party plugins loaded right now) and `suspects`. `FolderCatalog::open` loads it and moves
every `active` id into `suspects` before scanning — a non-empty `active` set at start-up means the
previous run died with the plugin loaded. `shutdown`, which `Drop` also calls, clears `active`, so
a clean exit leaves no suspects behind. Saves write a temporary file and rename it into place, so
a crash never leaves half a state file. First-party plugins are never put into `active`: they are
verified by hash, and a crash they cause must not be hidden behind "confirm this plugin".

**Review focus.** Items 1 and 6 land here. The names in `tests/catalog.rs` are the ones that
matter: `a_bundle_that_cannot_be_scanned_is_listed_as_broken` is the "broken bundle is reported,
not fatal" test that `shared-constraints.md` calls `a_broken_bundle_is_reported_not_fatal`, and
`a_bundle_that_does_not_match_the_manifest_is_broken_and_cannot_be_installed` (with
`an_installed_copy_that_changed_is_broken`) are the hash-verification tests it calls
`a_first_party_plugin_whose_hash_does_not_match_is_rejected`. Use the names in the test file; the
other pair is the review document's shorthand for the same tests.

- [ ] **Step 1: Write the failing tests for the vocabulary**

Create `crates/domain/src/plugin.rs` with **only** its `#[cfg(test)]` module, and declare the
module in `crates/domain/src/lib.rs` (`mod plugin;` after `mod graph;` and
`pub use plugin::{EffectState, PluginId};` after the `graph` re-export):

```rust
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_clap_kind_round_trips_to_its_plugin_id() {
        let id = PluginId("com.hai-fai.infamous.compressor".into());
        let kind = EffectKind::clap(&id);
        assert_eq!(kind.0, "clap:com.hai-fai.infamous.compressor");
        assert_eq!(kind.plugin_id(), Some(id));
    }

    #[test]
    fn built_in_and_empty_kinds_name_no_plugin() {
        assert_eq!(EffectKind("gain".into()).plugin_id(), None);
        assert_eq!(EffectKind("clap:".into()).plugin_id(), None);
    }

    #[test]
    fn states_compare_by_content_and_clone_cheaply() {
        let a = EffectState::new(vec![1, 2, 3]);
        assert_eq!(a, EffectState::new(vec![1, 2, 3]));
        assert_ne!(a, EffectState::new(vec![1]));
        assert_eq!(a.clone().as_bytes(), &[1, 2, 3]);
    }
}
```

`crates/application/src/plugin_ports.rs` gets no `#[cfg(test)]` module of its own — its behaviour
is tested through the catalog adapter, and the `tests/catalog.rs` written in Step 2 is its red: it
imports `infamous_application::{LocateError, PluginCatalog, PluginLocator, PluginOrigin,
PluginStatus}`, none of which exists until Step 4 creates the file.

- [ ] **Step 2: Write the failing tests**

Extend `crates/adapters/plugins/src/lib.rs` with this task's two modules — the finished file
(Task 12 adds `process_scanner`):

```rust
//! Plugin catalog adapter: finds plugin bundles, verifies first-party ones, installs, enables and
//! disables them, and keeps the crash list.

mod catalog;
mod layout;
mod manifest;
mod scanner;
mod state;

pub use catalog::{CatalogConfig, FolderCatalog};
pub use layout::PluginDirs;
pub use manifest::{MANIFEST_FILE, Manifest, ManifestEntry, hash_bundle};
pub use scanner::{BundleScanner, ScanError, ScanReport, ScannedPlugin, parse_report};
```

Create `crates/adapters/plugins/src/state.rs` with only its test module:

```rust
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn state_round_trips_through_a_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("nested/plugins-state.json");
        let mut state = CatalogState::default();
        state.enabled.insert("a".into());
        state.save(&path).unwrap();
        assert_eq!(CatalogState::load(&path), state);
    }

    #[test]
    fn missing_and_corrupt_files_give_the_empty_state() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state.json");
        assert_eq!(CatalogState::load(&path), CatalogState::default());
        fs::write(&path, b"{ not json").unwrap();
        assert_eq!(CatalogState::load(&path), CatalogState::default());
    }

    #[test]
    fn active_plugins_become_suspects_after_a_crash() {
        let mut state = CatalogState::default();
        state.active.insert("x".into());
        state.recover_from_crash();
        assert!(state.active.is_empty());
        assert!(state.suspects.contains("x"));
    }
}
```

Create `crates/adapters/plugins/tests/catalog.rs`, the integration tests over temporary folders and
a fake scanner. They exercise the catalog without loading a single real plugin, which is what lets
them run anywhere:

```rust
//! The folder catalog over temporary folders and a fake scanner.

#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

use std::collections::HashMap;
use std::fs;
use std::path::Path;
use std::sync::Arc;

use infamous_adapter_plugins::{
    BundleScanner, CatalogConfig, FolderCatalog, Manifest, ManifestEntry, PluginDirs, ScanError,
    ScannedPlugin, hash_bundle,
};
use infamous_application::{LocateError, PluginCatalog, PluginLocator, PluginOrigin, PluginStatus};
use infamous_domain::PluginId;

/// Answers scans by file name.
#[derive(Clone, Default)]
struct FakeScanner(Arc<HashMap<String, Result<Vec<ScannedPlugin>, ScanError>>>);

impl BundleScanner for FakeScanner {
    fn scan(&self, bundle: &Path) -> Result<Vec<ScannedPlugin>, ScanError> {
        let name = bundle.file_name().unwrap().to_string_lossy().into_owned();
        self.0
            .get(&name)
            .cloned()
            .unwrap_or_else(|| Err(ScanError(format!("no fake answer for {name}"))))
    }
}

fn plugin(id: &str) -> ScannedPlugin {
    ScannedPlugin {
        id: id.to_owned(),
        name: id.to_uppercase(),
        vendor: "Vendor".into(),
        version: "1.0.0".into(),
        description: None,
        features: vec!["audio-effect".into()],
    }
}

struct Env {
    dir: tempfile::TempDir,
    scanner: FakeScanner,
}

impl Env {
    /// One first-party bundle `fp.clap` (id `fp`) with a valid manifest, one third-party bundle
    /// `tp.clap` (id `tp`) in the third-party folder.
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let bundled = dir.path().join("bundled");
        fs::create_dir_all(&bundled).unwrap();
        fs::write(bundled.join("fp.clap"), b"first party").unwrap();
        let manifest = Manifest {
            schema: Manifest::SCHEMA,
            plugins: vec![ManifestEntry {
                file: "fp.clap".into(),
                sha256: hash_bundle(&bundled.join("fp.clap")).unwrap(),
                id: "fp".into(),
                version: "1.0.0".into(),
            }],
        };
        fs::write(
            bundled.join("manifest.json"),
            serde_json::to_vec(&manifest).unwrap(),
        )
        .unwrap();
        let third = dir.path().join("third");
        fs::create_dir_all(&third).unwrap();
        fs::write(third.join("tp.clap"), b"third party").unwrap();
        let answers = HashMap::from([
            ("fp.clap".to_owned(), Ok(vec![plugin("fp")])),
            ("tp.clap".to_owned(), Ok(vec![plugin("tp")])),
        ]);
        Self {
            dir,
            scanner: FakeScanner(Arc::new(answers)),
        }
    }

    fn config(&self, allow_third_party: bool) -> CatalogConfig {
        let root = self.dir.path();
        CatalogConfig {
            bundled_dir: root.join("bundled"),
            dirs: PluginDirs {
                managed: root.join("managed"),
                state_file: root.join("state/plugins-state.json"),
                third_party: vec![root.join("third")],
            },
            allow_third_party,
        }
    }

    fn open(&self, allow_third_party: bool) -> FolderCatalog {
        FolderCatalog::open(
            self.config(allow_third_party),
            Box::new(self.scanner.clone()),
        )
        .unwrap()
    }
}

fn id(text: &str) -> PluginId {
    PluginId(text.to_owned())
}

fn status_of(catalog: &FolderCatalog, plugin: &str) -> PluginStatus {
    catalog
        .list()
        .into_iter()
        .find(|p| p.id.0 == plugin)
        .unwrap_or_else(|| panic!("{plugin} is not listed"))
        .status
}

#[test]
fn a_bundled_plugin_is_available_and_third_party_is_hidden_by_default() {
    let env = Env::new();
    let catalog = env.open(false);
    let list = catalog.list();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].id, id("fp"));
    assert_eq!(list[0].origin, PluginOrigin::FirstParty);
    assert_eq!(list[0].status, PluginStatus::Available);
}

#[test]
fn install_then_enable_makes_the_plugin_locatable_and_survives_a_restart() {
    let env = Env::new();
    let catalog = env.open(false);
    assert_eq!(
        catalog.locate(&id("fp")),
        Err(LocateError::NotInstalled(id("fp")))
    );
    catalog.install(&id("fp")).unwrap();
    assert_eq!(status_of(&catalog, "fp"), PluginStatus::Disabled);
    assert_eq!(
        catalog.locate(&id("fp")),
        Err(LocateError::Disabled(id("fp")))
    );
    assert!(env.dir.path().join("managed/fp.clap").exists());

    catalog.set_enabled(&id("fp"), true).unwrap();
    let location = catalog.locate(&id("fp")).unwrap();
    assert_eq!(location.path, env.dir.path().join("managed/fp.clap"));
    assert_eq!(location.version, "1.0.0");
    drop(catalog);

    let reopened = env.open(false);
    assert_eq!(status_of(&reopened, "fp"), PluginStatus::Enabled);
}

#[test]
fn disabling_hides_the_plugin_from_the_engine() {
    let env = Env::new();
    let catalog = env.open(false);
    catalog.install(&id("fp")).unwrap();
    catalog.set_enabled(&id("fp"), true).unwrap();
    catalog.set_enabled(&id("fp"), false).unwrap();
    assert_eq!(
        catalog.locate(&id("fp")),
        Err(LocateError::Disabled(id("fp")))
    );
}

#[test]
fn an_available_plugin_cannot_be_enabled_before_it_is_installed() {
    let env = Env::new();
    let catalog = env.open(false);
    assert!(catalog.set_enabled(&id("fp"), true).is_err());
    assert!(catalog.set_enabled(&id("nope"), true).is_err());
}

#[test]
fn uninstall_returns_the_plugin_to_available_and_removes_the_file() {
    let env = Env::new();
    let catalog = env.open(false);
    catalog.install(&id("fp")).unwrap();
    catalog.set_enabled(&id("fp"), true).unwrap();
    catalog.uninstall(&id("fp")).unwrap();
    assert_eq!(status_of(&catalog, "fp"), PluginStatus::Available);
    assert!(!env.dir.path().join("managed/fp.clap").exists());
    // Installing again starts disabled: the enabled flag went with the plugin.
    catalog.install(&id("fp")).unwrap();
    assert_eq!(status_of(&catalog, "fp"), PluginStatus::Disabled);
}

#[test]
fn a_bundle_that_does_not_match_the_manifest_is_broken_and_cannot_be_installed() {
    let env = Env::new();
    fs::write(env.dir.path().join("bundled/fp.clap"), b"tampered").unwrap();
    let catalog = env.open(false);
    assert!(matches!(
        status_of(&catalog, "fp"),
        PluginStatus::Broken { reason } if reason.contains("does not match")
    ));
    assert!(catalog.install(&id("fp")).is_err());
    assert!(!env.dir.path().join("managed/fp.clap").exists());
}

#[test]
fn an_installed_copy_that_changed_is_broken() {
    let env = Env::new();
    let catalog = env.open(false);
    catalog.install(&id("fp")).unwrap();
    fs::write(env.dir.path().join("managed/fp.clap"), b"edited").unwrap();
    catalog.rescan().unwrap();
    assert!(matches!(
        status_of(&catalog, "fp"),
        PluginStatus::Broken { .. }
    ));
}

#[test]
fn a_bundle_that_cannot_be_scanned_is_listed_as_broken() {
    let mut env = Env::new();
    env.scanner = FakeScanner(Arc::new(HashMap::from([(
        "fp.clap".to_owned(),
        Err(ScanError("crashed while loading".into())),
    )])));
    let catalog = env.open(false);
    let entry = &catalog.list()[0];
    assert!(matches!(
        &entry.status,
        PluginStatus::Broken { reason } if reason == "crashed while loading"
    ));
}

#[test]
fn third_party_plugins_appear_disabled_when_the_setting_is_on() {
    let env = Env::new();
    let catalog = env.open(true);
    let list = catalog.list();
    assert_eq!(list.len(), 2);
    let third = list.iter().find(|p| p.id.0 == "tp").unwrap();
    assert_eq!(third.origin, PluginOrigin::ThirdParty);
    assert_eq!(third.status, PluginStatus::Disabled);
    assert!(catalog.install(&id("tp")).is_err());
    assert!(catalog.uninstall(&id("tp")).is_err());
}

#[test]
fn a_third_party_plugin_active_during_a_crash_needs_confirmation() {
    let env = Env::new();
    let catalog = env.open(true);
    catalog.set_enabled(&id("tp"), true).unwrap();
    catalog.locate(&id("tp")).unwrap();
    // The process dies here: no clean shutdown.
    std::mem::forget(catalog);

    let reopened = env.open(true);
    assert_eq!(status_of(&reopened, "tp"), PluginStatus::NeedsConfirmation);
    assert!(matches!(
        reopened.locate(&id("tp")),
        Err(LocateError::Unusable { .. })
    ));
    reopened.set_enabled(&id("tp"), true).unwrap();
    assert!(reopened.locate(&id("tp")).is_ok());
}

#[test]
fn a_clean_shutdown_leaves_no_suspects() {
    let env = Env::new();
    let catalog = env.open(true);
    catalog.set_enabled(&id("tp"), true).unwrap();
    catalog.locate(&id("tp")).unwrap();
    drop(catalog);
    let reopened = env.open(true);
    assert_eq!(status_of(&reopened, "tp"), PluginStatus::Enabled);
}

#[test]
fn first_party_plugins_never_enter_the_crash_list() {
    let env = Env::new();
    let catalog = env.open(false);
    catalog.install(&id("fp")).unwrap();
    catalog.set_enabled(&id("fp"), true).unwrap();
    catalog.locate(&id("fp")).unwrap();
    std::mem::forget(catalog);
    let reopened = env.open(false);
    assert_eq!(status_of(&reopened, "fp"), PluginStatus::Enabled);
}

#[test]
fn rescan_picks_up_files_added_later() {
    let env = Env::new();
    let catalog = env.open(true);
    fs::write(env.dir.path().join("third/late.clap"), b"x").unwrap();
    let list = catalog.rescan().unwrap();
    // The fake has no answer for it, so it shows up as broken rather than being ignored.
    assert!(list.iter().any(|p| matches!(
        &p.status,
        PluginStatus::Broken { reason } if reason.contains("late.clap")
    )));
}
```

Create `crates/adapters/plugins/tests/real_helper.rs` (see the ordering note above):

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

- [ ] **Step 3: Run to verify failure**

Run: `cargo test -p infamous-domain`, then `cargo test -p infamous-adapter-plugins --lib --test
catalog`.
Expected: both FAIL to compile. `domain` reports `EffectKind::clap`, `PluginId` and `EffectState`
not found in the new `plugin` module. The adapter crate reports `lib.rs` declares `mod catalog;`
but `src/catalog.rs` does not exist yet, its `pub use catalog::{CatalogConfig, FolderCatalog}`
names items that do not exist, the `state.rs` tests call `CatalogState::load`, `save` and
`recover_from_crash`, which do not exist, and neither the catalog ports nor `PluginId` exist to
import (Step 4 creates them). This command does not compile `tests/real_helper.rs` — that needs
`ProcessScanner` (Task 12).

- [ ] **Step 4: Implement**

`crates/domain/src/plugin.rs`, above the tests:

```rust
//! Identity of plugins and the saved state of an effect.

use std::sync::Arc;

use crate::stem::EffectKind;

/// Prefix of an [`EffectKind`] that names a CLAP plugin: `clap:<plugin id>`.
const CLAP_KIND_PREFIX: &str = "clap:";

/// The CLAP id of a plugin, for example `com.hai-fai.infamous.compressor`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PluginId(pub String);

/// The saved state of one effect: the opaque bytes its plugin wrote.
///
/// Cloning is cheap (shared bytes), so graphs that carry states stay cheap to copy and compare.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EffectState(Arc<[u8]>);

impl EffectState {
    /// A state made of `bytes`.
    pub fn new(bytes: Vec<u8>) -> Self {
        Self(bytes.into())
    }

    /// The saved bytes.
    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }
}

impl EffectKind {
    /// The kind of an effect that is the CLAP plugin `id`.
    pub fn clap(id: &PluginId) -> Self {
        Self(format!("{CLAP_KIND_PREFIX}{}", id.0))
    }

    /// The plugin this kind names, if it names one (built-in kinds return `None`).
    pub fn plugin_id(&self) -> Option<PluginId> {
        self.0
            .strip_prefix(CLAP_KIND_PREFIX)
            .filter(|id| !id.is_empty())
            .map(|id| PluginId(id.to_owned()))
    }
}
```

`crates/application/src/plugin_ports.rs` in full (no `#[cfg(test)]` module of its own; its
behaviour is tested through the catalog adapter of this task):

```rust
//! Ports for finding, installing and enabling plugins.

use std::path::PathBuf;

use infamous_domain::PluginId;

use crate::ports::PortError;

/// Who made a plugin.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PluginOrigin {
    /// Ships with the app and is verified by hash.
    FirstParty,
    /// Found in a system plugin folder; only usable with the experimental setting.
    ThirdParty,
}

/// Where a plugin is in its life cycle (spec section 6).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PluginStatus {
    /// Ships with the app but is not installed yet.
    Available,
    /// Installed and switched off; not loaded.
    Disabled,
    /// Installed and ready to load.
    Enabled,
    /// Cannot be used; the reason is shown to the user.
    Broken {
        /// Why.
        reason: String,
    },
    /// Was active during a crash; enabling it again asks for confirmation first.
    NeedsConfirmation,
}

/// What the catalog knows about one plugin.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginInfo {
    /// CLAP id.
    pub id: PluginId,
    /// Display name.
    pub name: String,
    /// Vendor.
    pub vendor: String,
    /// Version string of the installed or available file.
    pub version: String,
    /// One-line description.
    pub description: Option<String>,
    /// CLAP feature tags.
    pub features: Vec<String>,
    /// First or third party.
    pub origin: PluginOrigin,
    /// Life-cycle state.
    pub status: PluginStatus,
}

/// The file to load for a plugin.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginLocation {
    /// The CLAP bundle.
    pub path: PathBuf,
    /// Version of the file at `path`.
    pub version: String,
}

/// Why a plugin cannot be loaded right now.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum LocateError {
    /// No such plugin is installed.
    #[error("plugin {0:?} is not installed")]
    NotInstalled(PluginId),
    /// The plugin is installed but switched off.
    #[error("plugin {0:?} is disabled")]
    Disabled(PluginId),
    /// The plugin is installed but unusable (failed verification, scan failure, crash suspect).
    #[error("plugin {id:?} cannot be used: {reason}")]
    Unusable {
        /// The plugin.
        id: PluginId,
        /// Why.
        reason: String,
    },
}

/// Finds the file of an enabled plugin. Used by the audio engine when it creates an effect.
pub trait PluginLocator: Send + Sync {
    /// The file to load for `id`, or why there is none.
    fn locate(&self, id: &PluginId) -> Result<PluginLocation, LocateError>;
}

/// The plugin catalog: what exists, what is installed and what is enabled.
pub trait PluginCatalog: PluginLocator {
    /// Every known plugin.
    fn list(&self) -> Vec<PluginInfo>;
    /// Looks at the plugin folders again and returns the new list.
    fn rescan(&self) -> Result<Vec<PluginInfo>, PortError>;
    /// Installs an available plugin into the app-managed folder (disabled until enabled).
    fn install(&self, id: &PluginId) -> Result<(), PortError>;
    /// Removes an installed plugin; first-party plugins become available again.
    fn uninstall(&self, id: &PluginId) -> Result<(), PortError>;
    /// Enables or disables an installed plugin. Enabling a crash suspect confirms it.
    fn set_enabled(&self, id: &PluginId, enabled: bool) -> Result<(), PortError>;
}
```

`crates/application/src/lib.rs`: add `mod plugin_ports;` after `mod pipeline;`, and add:

```rust
pub use plugin_ports::{
    LocateError, PluginCatalog, PluginInfo, PluginLocation, PluginLocator, PluginOrigin,
    PluginStatus,
};
```

`state.rs`, above the tests:

```rust
//! The catalog's persistent state: which plugins are enabled and the crash list.

use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::path::Path;

use serde::{Deserialize, Serialize};

/// Saved between runs in `plugins-state.json`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct CatalogState {
    /// Ids of enabled plugins.
    #[serde(default)]
    pub enabled: BTreeSet<String>,
    /// Third-party plugins loaded right now; non-empty at start-up means a crash.
    #[serde(default)]
    pub active: BTreeSet<String>,
    /// Plugins that were active during a crash and need confirmation before loading again.
    #[serde(default)]
    pub suspects: BTreeSet<String>,
}

impl CatalogState {
    /// Reads the state; a missing or unreadable file gives the empty state.
    pub fn load(path: &Path) -> Self {
        match fs::read(path) {
            Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_else(|error| {
                tracing::warn!(
                    path = %path.display(),
                    %error,
                    "plugin state is unreadable, starting empty"
                );
                Self::default()
            }),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Self::default(),
            Err(error) => {
                tracing::warn!(path = %path.display(), %error, "cannot read the plugin state");
                Self::default()
            }
        }
    }

    /// Writes the state to a temporary file and renames it, so a crash never leaves half a file.
    pub fn save(&self, path: &Path) -> io::Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let temporary = path.with_extension("json.tmp");
        fs::write(&temporary, serde_json::to_vec_pretty(self)?)?;
        fs::rename(temporary, path)
    }

    /// Moves every active plugin to the suspects: the previous run did not end cleanly.
    pub fn recover_from_crash(&mut self) {
        let crashed = std::mem::take(&mut self.active);
        self.suspects.extend(crashed);
    }
}
```

(The `tracing::warn!` for the corrupt file is wrapped over four lines because a single line would
be 109 characters; the message and the call are otherwise unchanged.)

`crates/adapters/plugins/src/catalog.rs`, in full — the whole file, with no `#[cfg(test)]` module
of its own: every catalog test is in `tests/catalog.rs`:

```rust
//! The folder-based plugin catalog.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

use infamous_application::{
    LocateError, PluginCatalog, PluginInfo, PluginLocation, PluginLocator, PluginOrigin,
    PluginStatus, PortError,
};
use infamous_domain::PluginId;

use crate::layout::PluginDirs;
use crate::manifest::{MANIFEST_FILE, Manifest, ManifestEntry, hash_bundle};
use crate::scanner::{BundleScanner, ScannedPlugin};
use crate::state::CatalogState;

/// Where the catalog looks and what it may use.
#[derive(Debug, Clone)]
pub struct CatalogConfig {
    /// Read-only folder with the first-party bundles that ship with the app, and their manifest.
    pub bundled_dir: PathBuf,
    /// Installed-plugin folder, state file and third-party folders.
    pub dirs: PluginDirs,
    /// The experimental setting: list and load third-party plugins.
    pub allow_third_party: bool,
}

struct Entry {
    info: PluginInfo,
    path: PathBuf,
}

struct Inner {
    entries: Vec<Entry>,
    state: CatalogState,
}

/// The catalog over the bundled, installed and (optionally) third-party plugin folders.
pub struct FolderCatalog {
    config: CatalogConfig,
    scanner: Box<dyn BundleScanner>,
    inner: Mutex<Inner>,
}

fn port(message: impl Into<String>) -> PortError {
    PortError(message.into())
}

fn io_error(context: &str, error: io::Error) -> PortError {
    port(format!("{context}: {error}"))
}

/// The `.clap` files and directories in `dir`, sorted by name; a missing folder has none.
fn bundles_in(dir: &Path) -> Vec<PathBuf> {
    let Ok(read) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut found: Vec<PathBuf> = read
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "clap"))
        .collect();
    found.sort();
    found
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned())
}

fn stem(path: &Path) -> String {
    path.file_stem()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned())
}

/// Checks a first-party bundle against the manifest of its folder.
fn verify(bundle: &Path, manifest: Option<&Manifest>) -> Result<(), String> {
    let manifest = manifest.ok_or("the folder has no manifest")?;
    let entry = manifest
        .entry_for_file(&file_name(bundle))
        .ok_or("the manifest does not list this file")?;
    let hash = hash_bundle(bundle).map_err(|e| format!("cannot read the file: {e}"))?;
    if hash == entry.sha256 {
        Ok(())
    } else {
        Err("the file does not match the manifest (changed or damaged)".to_owned())
    }
}

fn info_from(scanned: ScannedPlugin, origin: PluginOrigin, status: PluginStatus) -> PluginInfo {
    PluginInfo {
        id: PluginId(scanned.id),
        name: scanned.name,
        vendor: scanned.vendor,
        version: scanned.version,
        description: scanned.description,
        features: scanned.features,
        origin,
        status,
    }
}

fn broken(bundle: &Path, origin: PluginOrigin, reason: String) -> Entry {
    Entry {
        info: PluginInfo {
            id: PluginId(stem(bundle)),
            name: file_name(bundle),
            vendor: String::new(),
            version: String::new(),
            description: None,
            features: Vec::new(),
            origin,
            status: PluginStatus::Broken { reason },
        },
        path: bundle.to_path_buf(),
    }
}

fn copy_tree(from: &Path, to: &Path) -> io::Result<()> {
    if from.is_dir() {
        fs::create_dir_all(to)?;
        for entry in fs::read_dir(from)? {
            let entry = entry?;
            copy_tree(&entry.path(), &to.join(entry.file_name()))?;
        }
        Ok(())
    } else {
        fs::copy(from, to).map(|_| ())
    }
}

fn remove_tree(path: &Path) -> io::Result<()> {
    if path.is_dir() {
        fs::remove_dir_all(path)
    } else {
        fs::remove_file(path)
    }
}

impl FolderCatalog {
    /// Opens the catalog: reads the saved state, treats plugins that were active at the last
    /// (unclean) exit as crash suspects, and scans the folders.
    pub fn open(config: CatalogConfig, scanner: Box<dyn BundleScanner>) -> Result<Self, PortError> {
        let mut state = CatalogState::load(&config.dirs.state_file);
        state.recover_from_crash();
        state
            .save(&config.dirs.state_file)
            .map_err(|e| io_error("cannot save the plugin state", e))?;
        let catalog = Self {
            config,
            scanner,
            inner: Mutex::new(Inner {
                entries: Vec::new(),
                state,
            }),
        };
        catalog.refresh(&mut catalog.lock());
        Ok(catalog)
    }

    /// Records a clean exit: no plugin is active any more. Also done on drop.
    pub fn shutdown(&self) {
        let mut inner = self.lock();
        if inner.state.active.is_empty() {
            return;
        }
        inner.state.active.clear();
        if let Err(error) = inner.state.save(&self.config.dirs.state_file) {
            tracing::warn!(%error, "cannot save the plugin state at shutdown");
        }
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn save(&self, inner: &Inner) -> Result<(), PortError> {
        inner
            .state
            .save(&self.config.dirs.state_file)
            .map_err(|e| io_error("cannot save the plugin state", e))
    }

    /// Rebuilds the entry list from the folders.
    fn refresh(&self, inner: &mut Inner) {
        let mut entries: Vec<Entry> = Vec::new();
        let installed = self.first_party(&self.config.dirs.managed, true, &inner.state);
        let available = self.first_party(&self.config.bundled_dir, false, &inner.state);
        let third_party = if self.config.allow_third_party {
            self.third_party(&inner.state)
        } else {
            Vec::new()
        };
        for entry in installed.into_iter().chain(available).chain(third_party) {
            if entries.iter().any(|e| e.info.id == entry.info.id) {
                tracing::debug!(id = %entry.info.id.0, "ignoring a second plugin with the same id");
            } else {
                entries.push(entry);
            }
        }
        entries.sort_by(|a, b| a.info.name.cmp(&b.info.name));
        inner.entries = entries;
    }

    fn first_party(&self, dir: &Path, installed: bool, state: &CatalogState) -> Vec<Entry> {
        let manifest = match Manifest::read(dir) {
            Ok(manifest) => manifest,
            Err(error) => {
                tracing::warn!(dir = %dir.display(), %error, "unreadable plugin manifest");
                None
            }
        };
        let mut entries = Vec::new();
        for bundle in bundles_in(dir) {
            if let Err(reason) = verify(&bundle, manifest.as_ref()) {
                entries.push(broken(&bundle, PluginOrigin::FirstParty, reason));
                continue;
            }
            match self.scanner.scan(&bundle) {
                Ok(plugins) => {
                    for scanned in plugins {
                        let status = match (installed, state.enabled.contains(&scanned.id)) {
                            (false, _) => PluginStatus::Available,
                            (true, true) => PluginStatus::Enabled,
                            (true, false) => PluginStatus::Disabled,
                        };
                        entries.push(Entry {
                            info: info_from(scanned, PluginOrigin::FirstParty, status),
                            path: bundle.clone(),
                        });
                    }
                }
                Err(error) => entries.push(broken(&bundle, PluginOrigin::FirstParty, error.0)),
            }
        }
        entries
    }

    fn third_party(&self, state: &CatalogState) -> Vec<Entry> {
        let mut entries = Vec::new();
        for dir in &self.config.dirs.third_party {
            for bundle in bundles_in(dir) {
                match self.scanner.scan(&bundle) {
                    Ok(plugins) => {
                        for scanned in plugins {
                            let status = if state.suspects.contains(&scanned.id) {
                                PluginStatus::NeedsConfirmation
                            } else if state.enabled.contains(&scanned.id) {
                                PluginStatus::Enabled
                            } else {
                                PluginStatus::Disabled
                            };
                            entries.push(Entry {
                                info: info_from(scanned, PluginOrigin::ThirdParty, status),
                                path: bundle.clone(),
                            });
                        }
                    }
                    Err(error) => {
                        entries.push(broken(&bundle, PluginOrigin::ThirdParty, error.0));
                    }
                }
            }
        }
        entries
    }

    fn write_installed_manifest(&self, manifest: &Manifest) -> Result<(), PortError> {
        let dir = &self.config.dirs.managed;
        fs::create_dir_all(dir).map_err(|e| io_error("cannot create the plugin folder", e))?;
        let json = serde_json::to_vec_pretty(manifest).map_err(|e| port(e.to_string()))?;
        let temporary = dir.join(format!("{MANIFEST_FILE}.tmp"));
        fs::write(&temporary, json).map_err(|e| io_error("cannot write the manifest", e))?;
        fs::rename(temporary, dir.join(MANIFEST_FILE))
            .map_err(|e| io_error("cannot write the manifest", e))
    }

    fn installed_manifest(&self) -> Manifest {
        Manifest::read(&self.config.dirs.managed)
            .ok()
            .flatten()
            .unwrap_or(Manifest {
                schema: Manifest::SCHEMA,
                plugins: Vec::new(),
            })
    }
}

impl Drop for FolderCatalog {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn find<'a>(inner: &'a Inner, id: &PluginId) -> Result<&'a Entry, PortError> {
    inner
        .entries
        .iter()
        .find(|e| &e.info.id == id)
        .ok_or_else(|| port(format!("unknown plugin {}", id.0)))
}

impl PluginLocator for FolderCatalog {
    fn locate(&self, id: &PluginId) -> Result<PluginLocation, LocateError> {
        let mut inner = self.lock();
        let entry = inner
            .entries
            .iter()
            .find(|e| &e.info.id == id)
            .ok_or_else(|| LocateError::NotInstalled(id.clone()))?;
        let location = PluginLocation {
            path: entry.path.clone(),
            version: entry.info.version.clone(),
        };
        let third_party = entry.info.origin == PluginOrigin::ThirdParty;
        match &entry.info.status {
            PluginStatus::Enabled => {}
            PluginStatus::Available => return Err(LocateError::NotInstalled(id.clone())),
            PluginStatus::Disabled => return Err(LocateError::Disabled(id.clone())),
            PluginStatus::Broken { reason } => {
                return Err(LocateError::Unusable {
                    id: id.clone(),
                    reason: reason.clone(),
                });
            }
            PluginStatus::NeedsConfirmation => {
                return Err(LocateError::Unusable {
                    id: id.clone(),
                    reason: "it was active during a crash; confirm it before loading it again"
                        .to_owned(),
                });
            }
        }
        if third_party
            && inner.state.active.insert(id.0.clone())
            && let Err(error) = inner.state.save(&self.config.dirs.state_file)
        {
            tracing::warn!(%error, "cannot record the active plugin for crash detection");
        }
        Ok(location)
    }
}

impl PluginCatalog for FolderCatalog {
    fn list(&self) -> Vec<PluginInfo> {
        self.lock().entries.iter().map(|e| e.info.clone()).collect()
    }

    fn rescan(&self) -> Result<Vec<PluginInfo>, PortError> {
        let mut inner = self.lock();
        self.refresh(&mut inner);
        Ok(inner.entries.iter().map(|e| e.info.clone()).collect())
    }

    fn install(&self, id: &PluginId) -> Result<(), PortError> {
        let mut inner = self.lock();
        let entry = find(&inner, id)?;
        if entry.info.origin != PluginOrigin::FirstParty
            || entry.info.status != PluginStatus::Available
        {
            return Err(port(format!("{} is not available for installation", id.0)));
        }
        let source = entry.path.clone();
        let name = file_name(&source);
        let bundled = Manifest::read(&self.config.bundled_dir)
            .map_err(|e| io_error("cannot read the bundled manifest", e))?
            .and_then(|m| m.entry_for_file(&name).cloned())
            .ok_or_else(|| port("the bundled manifest does not list this plugin"))?;

        let managed = &self.config.dirs.managed;
        fs::create_dir_all(managed).map_err(|e| io_error("cannot create the plugin folder", e))?;
        let partial = managed.join(format!("{name}.partial"));
        let target = managed.join(&name);
        let _ = remove_tree(&partial);
        copy_tree(&source, &partial).map_err(|e| io_error("cannot copy the plugin", e))?;
        let copied = hash_bundle(&partial).map_err(|e| io_error("cannot read the copy", e))?;
        if copied != bundled.sha256 {
            let _ = remove_tree(&partial);
            return Err(port(
                "the copy does not match the manifest; nothing was installed",
            ));
        }
        let _ = remove_tree(&target);
        fs::rename(&partial, &target).map_err(|e| io_error("cannot install the plugin", e))?;

        let mut manifest = self.installed_manifest();
        manifest.plugins.retain(|e| e.file != name);
        manifest.plugins.push(ManifestEntry { ..bundled });
        self.write_installed_manifest(&manifest)?;
        self.refresh(&mut inner);
        Ok(())
    }

    fn uninstall(&self, id: &PluginId) -> Result<(), PortError> {
        let mut inner = self.lock();
        let entry = find(&inner, id)?;
        let managed = &self.config.dirs.managed;
        if entry.info.origin != PluginOrigin::FirstParty || !entry.path.starts_with(managed) {
            return Err(port(format!("{} is not an installed plugin", id.0)));
        }
        let name = file_name(&entry.path);
        remove_tree(&entry.path).map_err(|e| io_error("cannot remove the plugin", e))?;
        let mut manifest = self.installed_manifest();
        manifest.plugins.retain(|e| e.file != name);
        self.write_installed_manifest(&manifest)?;
        inner.state.enabled.remove(&id.0);
        self.save(&inner)?;
        self.refresh(&mut inner);
        Ok(())
    }

    fn set_enabled(&self, id: &PluginId, enabled: bool) -> Result<(), PortError> {
        let mut inner = self.lock();
        match &find(&inner, id)?.info.status {
            PluginStatus::Available => {
                return Err(port(format!("{} is not installed", id.0)));
            }
            PluginStatus::Broken { reason } => {
                return Err(port(format!("{} cannot be used: {reason}", id.0)));
            }
            _ => {}
        }
        if enabled {
            inner.state.enabled.insert(id.0.clone());
            inner.state.suspects.remove(&id.0);
        } else {
            inner.state.enabled.remove(&id.0);
            inner.state.active.remove(&id.0);
        }
        self.save(&inner)?;
        let status = if enabled {
            PluginStatus::Enabled
        } else {
            PluginStatus::Disabled
        };
        if let Some(entry) = inner.entries.iter_mut().find(|e| &e.info.id == id) {
            entry.info.status = status;
        }
        Ok(())
    }
}
```

- [ ] **Step 5: Run to verify they pass**

Run: `cargo test -p infamous-domain -p infamous-application`, then `cargo test -p
infamous-adapter-plugins --lib --test catalog`.
Expected: PASS — the three `plugin.rs` tests and every existing test of `domain` and
`application`; then 12 unit tests (3 layout, 4 manifest, 2 scanner, 3 state) and the 13 tests of
`tests/catalog.rs`; `tests/real_helper.rs` runs from Task 12.

- [ ] **Step 6: Lint and commit**

Run: `cargo clippy -p infamous-domain -p infamous-application --all-targets --all-features` with
`-D warnings`, then `cargo clippy -p infamous-adapter-plugins --lib --test catalog
--all-features -- -D warnings`, then `cargo fmt --all --check`, `cargo xtask arch-check` and
`cargo deny check`. Expected: clean. The workspace-wide gates (`cargo clippy --workspace
--all-targets` and `mise run rs-check`) also compile `tests/real_helper.rs`, which needs
`ProcessScanner`; both are green from Task 12, and Task 10's workspace-wide run already covered
every other crate.

```bash
git add crates/domain crates/application crates/adapters/plugins
git commit -m "feat(application): add the plugin ports and the folder catalog"
```

# Task 3 — I2 (part 2): the catalog claims its plugins, recovers only dead owners, and the CLI test stops encoding the bug

> Task 3 of the plugin SDK follow-ups plan. Read [`shared-constraints.md`](shared-constraints.md) first.
>
> **Depends on:** Task 2 · **Can run in parallel with:** 1, 6, 10 (not with 2) · **Shared files (append conflicts possible):** `crates/adapters/plugins/src/catalog.rs` (also Tasks 13, 14, 16, 21 — strictly in that order), `apps/cli/tests/cli.rs` (Tasks 10, 11, 12)
> **Gates sub-project 4:** **yes**

Task 2 built the lease and the locked update. This task makes `FolderCatalog` use them:

- a managing catalog (`FolderCatalog::open`) acquires a `Lease` and recovers only entries whose owner is
  dead (`owner_is_alive`);
- `locate` of a third-party plugin *claims* it for this catalog's lease; a clean `shutdown` releases the claims;
- every state write (`set_enabled`, `uninstall`, `locate`, `shutdown`) is a `ledger::update`, i.e. a
  read-modify-write of the file on disk, and the catalog adopts the returned state;
- `rescan` reloads the state, so a plugin enabled by another process shows up as enabled;
- the read-only catalogs (`open_read_only`, `open_read_only_scanning`) take no lease and write nothing —
  unchanged.

The four catalog tests that model "the process dies" with `std::mem::forget(catalog)` keep a lease locked
for the rest of the test process, which now (correctly) reads as a live owner. They switch to
`FolderCatalog::crash(self)`: a documented, `#[doc(hidden)]` public method that releases the lock without
cleaning up, which is exactly what a dead process leaves.

**Files:**
- Modify: `crates/adapters/plugins/src/catalog.rs` (`FolderCatalog`, `open`, `shutdown`, `locate`, `rescan`, `uninstall`, `set_enabled`; remove `fn save`)
- Modify: `crates/adapters/plugins/src/state.rs`, `crates/adapters/plugins/src/ledger.rs` (delete the two `expect(dead_code)`)
- Modify: `crates/adapters/plugins/tests/catalog.rs` (replace 4 × `std::mem::forget`, add tests)
- Modify: `apps/cli/tests/cli.rs:~195-272` (`only_mutating_plugin_commands_recover_the_crash_ledger`, new test)

**Interfaces:**
- Consumes: `ledger::{Lease, owner_is_alive, update}`, `CatalogState::{claim, release, release_plugin, recover_from_crash}` (Task 2).
- Produces: `FolderCatalog::crash(self)` (test support, `#[doc(hidden)] pub`); no other public change. The on-disk
  format of Task 2.

- [ ] **Step 1: Write the failing tests**

In `crates/adapters/plugins/tests/catalog.rs`, replace each `std::mem::forget(catalog);` (four places: in
`a_third_party_plugin_active_during_a_crash_needs_confirmation`,
`a_corrupt_state_file_fails_closed_on_crash_suspects`, `first_party_plugins_never_enter_the_crash_list`,
`a_read_only_catalog_touches_neither_the_state_file_nor_the_folders`) with `catalog.crash();`, and add:

```rust
/// Review finding I2, first half: a second process that opens the catalog while the first one
/// is running must not turn the first one's loaded plugin into a crash suspect.
#[test]
fn a_second_catalog_does_not_suspect_a_plugin_the_first_one_has_loaded() {
    let env = Env::new();
    let first = env.open(true);
    first.set_enabled(&id("tp"), true).unwrap();
    first.locate(&id("tp")).unwrap();

    // `plugin enable …` in a terminal while the app runs: a managing catalog opens.
    let second = env.open(true);
    assert_eq!(status_of(&second, "tp"), PluginStatus::Enabled);
    drop(second);

    // The first catalog's entry survived the second one's open *and* its clean shutdown.
    let ledger: serde_json::Value = serde_json::from_slice(
        &fs::read(env.dir.path().join("state/plugins-state.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(ledger["active"], serde_json::json!(["tp"]), "{ledger}");
    assert_eq!(ledger["suspects"], serde_json::json!([]), "{ledger}");

    // And it is still armed: when the first one dies, the plugin is a suspect.
    first.crash();
    let reopened = env.open(true);
    assert_eq!(status_of(&reopened, "tp"), PluginStatus::NeedsConfirmation);
}

/// Review finding I2, second half: two catalogs must not overwrite each other's changes.
#[test]
fn a_second_catalog_sees_and_keeps_the_first_ones_changes() {
    let env = Env::new();
    let first = env.open(true);
    let second = env.open(true);
    first.set_enabled(&id("tp"), true).unwrap();
    // The second catalog never heard of it, and writes something else.
    second.install(&id("fp")).unwrap();
    second.set_enabled(&id("fp"), true).unwrap();
    // Before the fix this write replayed the second catalog's stale state and un-enabled `tp`.
    let list = first.rescan().unwrap();
    let status = |plugin: &str| list.iter().find(|p| p.id.0 == plugin).unwrap().status.clone();
    assert_eq!(status("tp"), PluginStatus::Enabled);
    assert_eq!(status("fp"), PluginStatus::Enabled);
}

/// A clean exit releases the claim; a crash leaves it for the next start to find.
#[test]
fn a_clean_shutdown_releases_the_claim_and_the_lease_file() {
    let env = Env::new();
    let catalog = env.open(true);
    catalog.set_enabled(&id("tp"), true).unwrap();
    catalog.locate(&id("tp")).unwrap();
    drop(catalog);
    let ledger: serde_json::Value = serde_json::from_slice(
        &fs::read(env.dir.path().join("state/plugins-state.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(ledger["active"], serde_json::json!([]), "{ledger}");
    assert_eq!(ledger["owners"], serde_json::json!({}), "{ledger}");
    let leases = env.dir.path().join("state/plugins-state.leases");
    assert_eq!(fs::read_dir(leases).unwrap().count(), 0, "a lease file was left behind");
}

/// Disabling a plugin from another process must not remove the claim of the process that has
/// it loaded.
#[test]
fn disabling_from_another_catalog_keeps_the_running_catalogs_claim() {
    let env = Env::new();
    let running = env.open(true);
    running.set_enabled(&id("tp"), true).unwrap();
    running.locate(&id("tp")).unwrap();
    let cli = env.open(true);
    cli.set_enabled(&id("tp"), false).unwrap();
    drop(cli);
    running.crash();
    let reopened = env.open(true);
    assert_eq!(status_of(&reopened, "tp"), PluginStatus::NeedsConfirmation);
}
```

Run: `cargo test -p infamous-adapter-plugins --test catalog`
Expected: FAIL to compile (`no method named crash`). After adding `crash` (Step 3 first block) and before
the rest, the new tests fail for the reasons the task states: `a_second_catalog_does_not_suspect…` — `tp`
is `NeedsConfirmation` in the second catalog; `a_second_catalog_sees_and_keeps…` — `tp` is `Disabled`;
`a_clean_shutdown_releases…` — `owners` is missing. Do the red in two sub-steps so you see those messages.

In `apps/cli/tests/cli.rs` add the black-box version (a running app is a held lease plus a ledger entry that
names it; the on-disk format is the one in Task 2):

```rust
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
    assert_eq!(state["active"], serde_json::json!(["com.example.running"]), "{state}");
    assert_eq!(state["owners"]["com.example.running"], serde_json::json!(["app-1"]), "{state}");
    assert_eq!(state["suspects"], serde_json::json!([]), "{state}");
    assert_eq!(state["enabled"], serde_json::json!(["com.example.running"]), "{state}");

    // The app died: the lock is gone with it, the file stays. Now it is a crash.
    drop(app);
    let out = run(&["plugin", "enable", "com.example.running"]);
    assert_eq!(out.status.code(), Some(1));
    let state = read_state();
    assert_eq!(state["active"], serde_json::json!([]), "{state}");
    assert_eq!(state["suspects"], serde_json::json!(["com.example.running"]), "{state}");
}
```

(If Task 11 has already landed on the integration branch, `plugin` commands need an existing scan helper:
add `.arg("--scan-helper").arg(env!("CARGO_BIN_EXE_infamous-audio"))` to that `Command` — the file is never
executed, there are no bundles to scan.) Then fix the old test's contract text: the doc comment of
`only_mutating_plugin_commands_recover_the_crash_ledger` (line ~195) currently says the managing commands
"recover the ledger" for any `active` entry; reword its last paragraph to

```rust
/// … The managing subcommands keep the full semantics for an entry nobody can vouch for: this
/// ledger names no owner (a file written before owners existed), so opening the catalog recovers
/// it. An entry whose owner is alive is *not* recovered — see
/// `a_plugin_command_leaves_a_running_apps_ledger_entry_alone`.
```

(its assertions stay: the raw `{"active": [...]}` ledger is ownerless).

- [ ] **Step 2: Run to verify the CLI test fails**

Run: `cargo test -p infamous-cli --test cli a_plugin_command_leaves`
Expected: FAIL at the first `active` assertion (`[]` instead of `["com.example.running"]`): the CLI
recovers a live app's entry. This is the bug.

- [ ] **Step 3: Implement**

`catalog.rs` — imports: replace `use crate::state::CatalogState;` by
```rust
use crate::ledger::{self, Lease};
use crate::state::CatalogState;
```
Add the field (after `scans`):
```rust
    /// Proof that this process is alive; `None` for the read-only catalogs, which own nothing.
    lease: Option<Lease>,
```
Set `lease: None` in `open_read_only` and `open_read_only_scanning`. Replace `open`:

```rust
    pub fn open(config: CatalogConfig, scanner: Box<dyn BundleScanner>) -> Result<Self, PortError> {
        let state_file = config.dirs.state_file.clone();
        // The lease comes first: nothing is claimed before it exists, and once it is locked
        // every other process sees this one as alive.
        let lease = Lease::acquire(&state_file)
            .map_err(|e| io_error("cannot take the plugin ledger lease", e))?;
        // Only entries whose owner is dead are crashes; a running app's entries stay (I2).
        let (state, ()) = ledger::update(&state_file, |state| {
            state.recover_from_crash(&|lease_id| ledger::owner_is_alive(&state_file, lease_id));
        })
        .map_err(|e| io_error("cannot save the plugin state", e))?;
        let catalog = Self {
            config,
            scanner,
            read_only: false,
            scans: true,
            lease: Some(lease),
            inner: Mutex::new(Inner {
                entries: Vec::new(),
                state,
            }),
        };
        catalog.refresh(&mut catalog.lock());
        Ok(catalog)
    }
```
Replace `shutdown` and `save`:

```rust
    /// Records a clean exit: this process no longer has any plugin loaded, and the state file is
    /// rewritten in a known-good shape, so a corrupt file's fail-closed flag is cleared. Other
    /// processes' claims are left alone. Also done on drop; the lease file goes last (when the
    /// field drops), so no claim ever outlives its lease by design.
    pub fn shutdown(&self) {
        let Some(lease) = &self.lease else {
            return;
        };
        let lease_id = lease.id().to_owned();
        let mut inner = self.lock();
        let released = self.update_state(&mut inner, |state| {
            state.release(&lease_id);
            state.unverified = false;
        });
        if let Err(error) = released {
            tracing::warn!(%error, "cannot save the plugin state at shutdown");
        }
    }

    /// Test support: behaves like a process that died. The lease lock is released but nothing
    /// is cleaned up — the ledger keeps this catalog's claims, the lease file stays.
    #[doc(hidden)]
    pub fn crash(mut self) {
        if let Some(lease) = self.lease.take() {
            lease.abandon();
        }
    }

    /// Runs `change` on the state file as it is now, under the ledger lock, and adopts the
    /// result as this catalog's view of the state.
    fn update_state<R>(
        &self,
        inner: &mut Inner,
        change: impl FnOnce(&mut CatalogState) -> R,
    ) -> Result<R, PortError> {
        let (state, result) = ledger::update(&self.config.dirs.state_file, change)
            .map_err(|e| io_error("cannot save the plugin state", e))?;
        inner.state = state;
        Ok(result)
    }
```
(delete the old `fn save`). `locate`: replace the final `if third_party && inner.state.active.insert … }` block with

```rust
        if third_party && let Some(lease) = &self.lease {
            let mine = inner
                .state
                .owners
                .get(&id.0)
                .is_some_and(|owners| owners.contains(lease.id()));
            if !mine {
                let (plugin, lease_id) = (id.0.clone(), lease.id().to_owned());
                if let Err(error) = self.update_state(&mut inner, |state| state.claim(&plugin, &lease_id)) {
                    tracing::warn!(%error, "cannot record the active plugin for crash detection");
                }
            }
        }
```
(the `Ok(location)` that follows stays.)
`rescan`: first line after the `scans` check and `let mut inner = self.lock();` add
`inner.state = CatalogState::load(&self.config.dirs.state_file);` (another process may have changed it).
`uninstall`: replace `inner.state.enabled.remove(&id.0); self.save(&inner)?;` with
```rust
        let plugin = id.0.clone();
        self.update_state(&mut inner, |state| {
            state.enabled.remove(&plugin);
        })?;
```
`set_enabled`: replace the `if enabled { … } else { … } self.save(&inner)?;` block with
```rust
        let plugin = id.0.clone();
        let lease_id = self.lease.as_ref().map(|lease| lease.id().to_owned());
        self.update_state(&mut inner, |state| {
            if enabled {
                state.enabled.insert(plugin.clone());
                state.suspects.remove(&plugin);
            } else {
                state.enabled.remove(&plugin);
                // Only this process's own claim: a plugin the running app has loaded stays
                // armed until the app exits.
                if let Some(lease_id) = &lease_id {
                    state.release_plugin(&plugin, lease_id);
                }
            }
        })?;
```
Delete the `#![cfg_attr(not(test), expect(dead_code…))]` of `ledger.rs` and the same attribute on `impl CatalogState`
in `state.rs`; remove the transitional comment and `|_| false` line.

- [ ] **Step 4: Run to verify they pass**

Run: `cargo test -p infamous-adapter-plugins && cargo test -p infamous-cli`
Expected: all green, including the pre-existing `a_read_only_scanning_catalog_lists_without_touching_the_ledger`
(raw ownerless ledger → recovered by `open`) and the CLI `list`/`scan` byte-for-byte assertions.

- [ ] **Step 5: Gate and commit**

```bash
mise run rs-check
git add crates/adapters/plugins apps/cli/tests
git commit -m "fix(plugins): recover the crash ledger only from dead owners"
```

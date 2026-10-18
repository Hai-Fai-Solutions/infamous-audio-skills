# Task 13 — M7: install never deletes the old plugin first, and a newer bundled version is offered

> Task 13 of the plugin SDK follow-ups plan. Read [`shared-constraints.md`](shared-constraints.md) first.
>
> **Depends on:** Task 3 (state writes go through `update_state`) · **Can run in parallel with:** Tasks outside `crates/adapters/plugins/src/catalog.rs`, `crates/application/src/{plugin_ports,plugin_handler,fakes}.rs` · **Shared files (append conflicts possible):** `catalog.rs` (Tasks 3, 14, 16, 21 — in that order), `apps/cli/src/main.rs` (Tasks 10–12)
> **Gates sub-project 4:** no (advised before app-shell Task 32, the plugin manager, which should show "update available")

**The gaps (review M7).**
1. `FolderCatalog::install` copies the bundle to `<name>.partial`, hashes it, then **deletes the installed
   bundle** (`remove_tree(&target)`) and renames the partial into place. If the rename fails (full disk,
   permissions, a crash between the two calls), the user's previously installed plugin is gone.
2. `refresh` merges the installed, bundled and third-party lists and the first entry with an id wins, so an
   installed first-party plugin always shadows its bundled twin. After an app update ships a newer compressor
   the user keeps the old one, is never told, and `install` refuses ("not available for installation").

**The fix.**
1. `replace_bundle(partial, target)`: rename the old bundle aside (`<name>.old`), rename the new one in, then
   delete the old; if the second rename fails, put the old one back. The window in which `target` is missing is
   two renames wide; a crash inside it leaves `<name>.old` and no `<name>` — the plugin then reads as available
   again and a reinstall repairs it (documented, not fixed: a journal would be disproportionate).
2. `PluginInfo.update_available: Option<String>`: for an installed first-party plugin whose bundled twin has a
   newer version (dotted numbers, compared numerically), the bundled version. `install` on such a plugin is an
   **upgrade**: it copies the *bundled* bundle over the installed one with the same verified, atomic replacement,
   and the plugin keeps its enabled state (the state is keyed by plugin id).

**Not fixed.** Windows/NTFS cannot rename over an open library; the platform is out of scope (Task 10).
Unsigned manifests and TOCTOU are Task 16's documentation.

**Files:**
- Modify: `crates/application/src/plugin_ports.rs:~38-55` (`PluginInfo.update_available`), `crates/application/src/plugin_handler.rs:~68` and `crates/application/src/fakes.rs:~851` (test literals)
- Modify: `crates/adapters/plugins/src/catalog.rs` (`Entry: Clone`, `Inner.bundled`, `replace_bundle`, `version_is_newer`, `refresh`, `install`, `info_from`, `broken`)
- Modify: `apps/cli/src/main.rs` (`plugin_line`, `plugins`)
- Test: `catalog.rs` `mod tests`, `crates/adapters/plugins/tests/catalog.rs`, `apps/cli/src/main.rs` `mod tests`

**Interfaces:**
- Consumes: `Manifest`, `hash_bundle`, `CatalogState` via `update_state` (Task 3), `copy_tree`, `remove_tree`.
- Produces: `PluginInfo.update_available: Option<String>` (public field; every literal needs it: `catalog.rs` ×2, `plugin_handler.rs` test, `fakes.rs` test); private `fn replace_bundle(partial: &Path, target: &Path) -> io::Result<()>`; private `fn version_is_newer(candidate: &str, installed: &str) -> bool`; CLI `fn plugin_line(plugin: &PluginInfo) -> String`.

- [ ] **Step 1: Write the failing tests**

`catalog.rs` `mod tests` (unit, pure):

```rust
    #[test]
    fn replacing_a_bundle_swaps_it_and_leaves_no_backup() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("p.clap");
        let partial = dir.path().join("p.clap.partial");
        fs::write(&target, b"old").unwrap();
        fs::write(&partial, b"new").unwrap();
        replace_bundle(&partial, &target).unwrap();
        assert_eq!(fs::read(&target).unwrap(), b"new");
        assert!(!partial.exists());
        assert!(!dir.path().join("p.clap.old").exists(), "the backup must go");
    }

    #[test]
    fn replacing_a_directory_bundle_swaps_the_whole_tree() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("p.clap");
        let partial = dir.path().join("p.clap.partial");
        fs::create_dir_all(target.join("Contents")).unwrap();
        fs::write(target.join("Contents/old"), b"old").unwrap();
        fs::create_dir_all(partial.join("Contents")).unwrap();
        fs::write(partial.join("Contents/new"), b"new").unwrap();
        replace_bundle(&partial, &target).unwrap();
        assert!(target.join("Contents/new").exists());
        assert!(!target.join("Contents/old").exists());
        assert!(!dir.path().join("p.clap.old").exists());
    }

    /// Review finding M7: the old plugin must survive an install that fails half way. The new
    /// bundle is missing here, so moving it into place fails *after* the old one was set aside.
    #[test]
    fn a_failing_replace_keeps_the_old_bundle() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("p.clap");
        fs::write(&target, b"old").unwrap();
        let missing = dir.path().join("p.clap.partial");
        assert!(replace_bundle(&missing, &target).is_err());
        assert_eq!(fs::read(&target).unwrap(), b"old", "the installed plugin was lost");
        assert!(!dir.path().join("p.clap.old").exists());
    }

    #[test]
    fn versions_compare_numerically_and_unreadable_ones_never_win() {
        assert!(version_is_newer("1.10.0", "1.9.0"));
        assert!(version_is_newer("2.0.0", "1.99.99"));
        assert!(version_is_newer("1.0.1", "1.0"));
        assert!(!version_is_newer("1.0", "1.0.0"), "missing parts count as zero");
        assert!(!version_is_newer("1.0.0", "1.0.0"));
        assert!(!version_is_newer("0.9.0", "1.0.0"));
        assert!(version_is_newer("1.2.0-beta", "1.1.0"), "a suffix after - or + is ignored");
        assert!(!version_is_newer("garbage", "1.0.0"));
        assert!(!version_is_newer("1.0.0", ""));
    }
```

`tests/catalog.rs` (integration; a scanner that reads the version from the file, since the existing
`FakeScanner` answers by file name):

```rust
/// Reports version 2.0.0 for a file whose content ends in `v2`, 1.0.0 otherwise.
struct ByContent;

impl BundleScanner for ByContent {
    fn scan(&self, bundle: &Path) -> Result<Vec<ScannedPlugin>, ScanError> {
        let bytes = fs::read(bundle).map_err(|e| ScanError(e.to_string()))?;
        let version = if bytes.ends_with(b"v2") { "2.0.0" } else { "1.0.0" };
        Ok(vec![ScannedPlugin {
            version: version.to_owned(),
            ..plugin("fp")
        }])
    }
}

/// Replaces the bundled copy of `fp` by a version-2 build and re-signs the bundled manifest.
fn ship_version_two(env: &Env) {
    let bundled = env.dir.path().join("bundled");
    fs::write(bundled.join("fp.clap"), b"first party v2").unwrap();
    let manifest = Manifest {
        schema: Manifest::SCHEMA,
        plugins: vec![ManifestEntry {
            file: "fp.clap".into(),
            sha256: hash_bundle(&bundled.join("fp.clap")).unwrap(),
            id: "fp".into(),
            version: "2.0.0".into(),
        }],
    };
    fs::write(bundled.join("manifest.json"), serde_json::to_vec(&manifest).unwrap()).unwrap();
}

/// Review finding M7: the installed copy used to shadow a newer bundled one for ever.
#[test]
fn a_newer_bundled_version_is_offered_and_upgrades_in_place() {
    let env = Env::new();
    let catalog = FolderCatalog::open(env.config(false), Box::new(ByContent)).unwrap();
    catalog.install(&id("fp")).unwrap();
    catalog.set_enabled(&id("fp"), true).unwrap();
    let before = catalog.list().into_iter().find(|p| p.id.0 == "fp").unwrap();
    assert_eq!(before.version, "1.0.0");
    assert_eq!(before.update_available, None);

    ship_version_two(&env); // the app was updated
    let after = catalog
        .rescan()
        .unwrap()
        .into_iter()
        .find(|p| p.id.0 == "fp")
        .unwrap();
    assert_eq!(after.status, PluginStatus::Enabled, "the installed copy still shows");
    assert_eq!(after.version, "1.0.0");
    assert_eq!(after.update_available.as_deref(), Some("2.0.0"));

    catalog.install(&id("fp")).unwrap(); // the upgrade
    let upgraded = catalog.list().into_iter().find(|p| p.id.0 == "fp").unwrap();
    assert_eq!(upgraded.version, "2.0.0");
    assert_eq!(upgraded.update_available, None);
    assert_eq!(upgraded.status, PluginStatus::Enabled, "an upgrade keeps the plugin enabled");
    assert_eq!(
        fs::read(env.dir.path().join("managed/fp.clap")).unwrap(),
        b"first party v2"
    );
    assert!(!env.dir.path().join("managed/fp.clap.old").exists());
    assert!(!env.dir.path().join("managed/fp.clap.partial").exists());
}

#[test]
fn an_up_to_date_installed_plugin_cannot_be_installed_again() {
    let env = Env::new();
    let catalog = env.open(false);
    catalog.install(&id("fp")).unwrap();
    assert!(catalog.install(&id("fp")).is_err());
}

#[test]
fn a_damaged_bundled_upgrade_is_not_offered() {
    let env = Env::new();
    let catalog = FolderCatalog::open(env.config(false), Box::new(ByContent)).unwrap();
    catalog.install(&id("fp")).unwrap();
    ship_version_two(&env);
    // The shipped file no longer matches its manifest.
    fs::write(env.dir.path().join("bundled/fp.clap"), b"tampered v2").unwrap();
    let listed = catalog.rescan().unwrap();
    let fp = listed.iter().find(|p| p.id.0 == "fp").unwrap();
    assert_eq!(fp.update_available, None);
    assert!(catalog.install(&id("fp")).is_err());
}
```

CLI (`apps/cli/src/main.rs` `mod tests`):

```rust
    #[test]
    fn an_available_update_is_shown_in_the_plugin_list() {
        let mut plugin = PluginInfo {
            id: PluginId("com.example.a".into()),
            name: "A".into(),
            vendor: String::new(),
            version: "1.0.0".into(),
            description: None,
            features: Vec::new(),
            origin: infamous_application::PluginOrigin::FirstParty,
            status: PluginStatus::Enabled,
            update_available: None,
        };
        assert_eq!(plugin_line(&plugin), "com.example.a  enabled  A 1.0.0");
        plugin.update_available = Some("1.1.0".into());
        assert_eq!(
            plugin_line(&plugin),
            "com.example.a  enabled  A 1.0.0  (update to 1.1.0: infamous-audio plugin install com.example.a)"
        );
    }
```
(import `PluginInfo` from `infamous_application`.)

- [ ] **Step 2: Run to verify they fail**

Run: `cargo test -p infamous-adapter-plugins -p infamous-cli`
Expected: FAIL to compile (`update_available` is not a field; `replace_bundle`, `version_is_newer` and
`plugin_line` do not exist). Add the field and fix the four literals first, then add the helpers of Step 3
but **leave `install` and `refresh` as they are**, and run again: `a_newer_bundled_version_is_offered_and_upgrades_in_place`
fails with `left: None, right: Some("2.0.0")` — the shadowing. The three `replace_bundle` tests pass at
that point because the helper is new; they are the regression net for the swap, and they pin what the old
inline `remove_tree(target)`-then-`rename` could never do: survive a failing second step (an end-to-end
install cannot be made to fail on demand, so the helper is tested directly).

- [ ] **Step 3: Implement**

`plugin_ports.rs` — after `status`:
```rust
    /// For an installed first-party plugin: the version of the newer bundled copy, if the app
    /// ships one. `install` upgrades to it.
    pub update_available: Option<String>,
```
Add `update_available: None,` to the literals in `catalog.rs` (`info_from`, `broken`), `plugin_handler.rs`
and `fakes.rs` tests.

`catalog.rs`:

```rust
#[derive(Clone)]
struct Entry {
    info: PluginInfo,
    path: PathBuf,
}

struct Inner {
    entries: Vec<Entry>,
    /// The bundled (not installed) first-party entries of the last refresh: where an upgrade
    /// copies from, even though the installed twin shadows them in `entries`.
    bundled: Vec<Entry>,
    state: CatalogState,
}
```
(add `bundled: Vec::new(),` in the three `Inner { … }` literals), and

```rust
/// The name a bundle is parked under while its replacement moves in.
fn backup_path(target: &Path) -> PathBuf {
    let mut name = target.file_name().unwrap_or_default().to_os_string();
    name.push(".old");
    target.with_file_name(name)
}

/// Puts the verified copy at `partial` in place of `target` without ever leaving the user
/// without a plugin: the old bundle is renamed aside first and removed only after the new one
/// is in place; when moving the new one fails the old one is put back (review finding M7).
/// A crash between the two renames leaves `<name>.old` and no `<name>` — the plugin reads as
/// available again and installing it once more repairs that.
fn replace_bundle(partial: &Path, target: &Path) -> io::Result<()> {
    let backup = backup_path(target);
    let _ = remove_tree(&backup); // a leftover of an earlier interrupted install
    let had_old = target.exists();
    if had_old {
        fs::rename(target, &backup)?;
    }
    match fs::rename(partial, target) {
        Ok(()) => {
            if had_old {
                let _ = remove_tree(&backup);
            }
            Ok(())
        }
        Err(error) => {
            if had_old {
                let _ = fs::rename(&backup, target);
            }
            Err(error)
        }
    }
}

/// The numeric parts of a dotted version; anything after `-` or `+` is ignored.
fn version_parts(version: &str) -> Option<Vec<u64>> {
    let core = version.split(['-', '+']).next()?;
    core.split('.').map(|part| part.parse().ok()).collect()
}

/// True when `candidate` is a strictly newer dotted-number version than `installed`; a version
/// that cannot be read never wins (no spurious upgrade offers).
fn version_is_newer(candidate: &str, installed: &str) -> bool {
    let (Some(mut new), Some(mut old)) = (version_parts(candidate), version_parts(installed)) else {
        return false;
    };
    let length = new.len().max(old.len());
    new.resize(length, 0);
    old.resize(length, 0);
    new > old
}
```

`refresh`:

```rust
    fn refresh(&self, inner: &mut Inner) {
        let mut installed = self.first_party(&self.config.dirs.managed, true, &inner.state);
        let available = self.first_party(&self.config.bundled_dir, false, &inner.state);
        // An installed plugin whose bundled twin is newer is not hidden by it, but says so.
        for entry in &mut installed {
            entry.info.update_available = available
                .iter()
                .find(|bundled| {
                    bundled.info.id == entry.info.id
                        && bundled.info.status == PluginStatus::Available
                        && version_is_newer(&bundled.info.version, &entry.info.version)
                })
                .map(|bundled| bundled.info.version.clone());
        }
        let third_party = if self.config.allow_third_party {
            self.third_party(&inner.state)
        } else {
            Vec::new()
        };
        let mut entries: Vec<Entry> = Vec::new();
        for entry in installed
            .into_iter()
            .chain(available.iter().cloned())
            .chain(third_party)
        {
            if entries.iter().any(|e| e.info.id == entry.info.id) {
                tracing::debug!(id = %entry.info.id.0, "ignoring a second plugin with the same id");
            } else {
                entries.push(entry);
            }
        }
        entries.sort_by(|a, b| a.info.name.cmp(&b.info.name));
        inner.entries = entries;
        inner.bundled = available;
    }
```

`install` becomes (whole function; the parts that are new are the `upgrade`/`source` logic and the
`replace_bundle` call):

```rust
    fn install(&self, id: &PluginId) -> Result<(), PortError> {
        self.refuse_mutation()?;
        let mut inner = self.lock();
        let entry = find(&inner, id)?;
        let upgrade = entry.info.update_available.is_some();
        let installable = entry.info.origin == PluginOrigin::FirstParty
            && (entry.info.status == PluginStatus::Available || upgrade);
        if !installable {
            return Err(port(format!("{} is not available for installation", id.0)));
        }
        // An upgrade copies from the bundled twin; the installed entry shadows it in the list.
        let source = if upgrade {
            inner
                .bundled
                .iter()
                .find(|bundled| &bundled.info.id == id)
                .map(|bundled| bundled.path.clone())
                .ok_or_else(|| port("the bundled copy is gone; scan again"))?
        } else {
            entry.path.clone()
        };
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
        if let Err(error) = replace_bundle(&partial, &target) {
            let _ = remove_tree(&partial);
            return Err(io_error("cannot install the plugin", error));
        }

        let mut manifest = self.installed_manifest();
        manifest.plugins.retain(|e| e.file != name);
        manifest.plugins.push(ManifestEntry { ..bundled });
        self.write_installed_manifest(&manifest)?;
        self.refresh(&mut inner);
        Ok(())
    }
```

(`copy_tree(&source, &partial)` keeps its current two-argument form here; Task 16 changes it.)

CLI (add `PluginInfo` to the `infamous_application` import): in `plugins`, print `plugin_line(&plugin)`:

```rust
/// One line of `plugin list`.
fn plugin_line(plugin: &PluginInfo) -> String {
    let mut line = format!(
        "{}  {}  {} {}",
        plugin.id.0,
        status_text(&plugin.status),
        plugin.name,
        plugin.version
    );
    if let Some(newer) = &plugin.update_available {
        line.push_str(&format!(
            "  (update to {newer}: infamous-audio plugin install {})",
            plugin.id.0
        ));
    }
    line
}
```
and `println!("{}", plugin_line(&plugin));` in the `PluginsListed | PluginsRescanned` arm.

- [ ] **Step 4: Run to verify they pass**

Run: `cargo test --workspace`
Expected: PASS.

- [ ] **Step 5: Gate and commit**

```bash
mise run rs-check
git add crates/application crates/adapters/plugins apps/cli
git commit -m "fix(plugins): replace a bundle atomically and offer newer bundled versions"
```

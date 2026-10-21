//! The folder catalog over temporary folders and a fake scanner.

#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

use std::collections::HashMap;
use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use infamous_adapter_plugins::{
    BundleScanner, CatalogConfig, FolderCatalog, Manifest, ManifestEntry, PluginDirs,
    SCAN_PARALLELISM, ScanError, ScannedPlugin, hash_bundle,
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

/// The enabled set is **written to the ledger** and **read back from it**: a plugin that
/// was enabled must still be enabled when the catalogue is opened again from the same
/// file. The ledger is shared state (the app and the CLI write to it), so the file — not
/// the catalogue's memory — is what holds the answer.
#[test]
fn the_enabled_set_is_written_to_the_ledger_and_read_back() {
    let env = Env::new();
    let catalog = env.open(false);
    catalog.install(&id("fp")).unwrap();
    catalog.set_enabled(&id("fp"), true).unwrap();

    // The ledger names the plugin as enabled.
    assert_eq!(ledger(&env)["enabled"], serde_json::json!(["fp"]));

    // The catalogue is closed and opened again from the same file: the plugin is still
    // enabled, and the ledger still says so.
    drop(catalog);
    let reopened = env.open(false);
    assert_eq!(status_of(&reopened, "fp"), PluginStatus::Enabled);
    assert_eq!(ledger(&env)["enabled"], serde_json::json!(["fp"]));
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
fn a_bundle_that_changes_after_the_scan_is_refused_by_locate() {
    let env = Env::new();
    let catalog = env.open(false);
    catalog.install(&id("fp")).unwrap();
    catalog.set_enabled(&id("fp"), true).unwrap();
    assert!(catalog.locate(&id("fp")).is_ok());
    // Between the scan and the load, the managed copy is rewritten.
    fs::write(
        env.dir.path().join("managed/fp.clap"),
        b"tampered after the scan",
    )
    .unwrap();
    let error = catalog.locate(&id("fp")).unwrap_err();
    assert!(matches!(error, LocateError::Unusable { .. }), "{error:?}");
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
    catalog.crash();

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
fn a_corrupt_state_file_fails_closed_on_crash_suspects() {
    let env = Env::new();
    let catalog = env.open(true);
    catalog.set_enabled(&id("tp"), true).unwrap();
    catalog.locate(&id("tp")).unwrap();
    // The process dies here: tp stays active and becomes a crash suspect.
    catalog.crash();
    // Then the state file is damaged: nothing in it can be read any more.
    fs::write(
        env.dir.path().join("state/plugins-state.json"),
        b"{ truncated",
    )
    .unwrap();

    let reopened = env.open(true);
    // Fail closed: the lost file may have held suspects, so every third-party plugin
    // needs confirmation again rather than coming back as plain Disabled.
    assert_eq!(status_of(&reopened, "tp"), PluginStatus::NeedsConfirmation);
    assert!(matches!(
        reopened.locate(&id("tp")),
        Err(LocateError::Unusable { .. })
    ));
    // Explicitly enabling it is the confirmation, and it sticks.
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
    catalog.crash();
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

#[test]
fn a_read_only_catalog_touches_neither_the_state_file_nor_the_folders() {
    let env = Env::new();
    let catalog = env.open(true);
    catalog.set_enabled(&id("tp"), true).unwrap();
    catalog.locate(&id("tp")).unwrap();
    // The process dies here: tp stays active in the ledger.
    catalog.crash();
    let ledger = env.dir.path().join("state/plugins-state.json");
    let before = fs::read(&ledger).unwrap();

    let view = FolderCatalog::open_read_only(env.config(true), Box::new(env.scanner.clone()));
    assert_eq!(
        fs::read(&ledger).unwrap(),
        before,
        "opening the view touched the ledger"
    );
    // No scan happened and nothing is listed; locating fails without recording anything.
    assert!(view.list().is_empty());
    assert!(matches!(
        view.locate(&id("tp")),
        Err(LocateError::NotInstalled(_))
    ));
    // Every mutation is refused.
    assert!(view.rescan().is_err());
    assert!(view.install(&id("fp")).is_err());
    assert!(view.uninstall(&id("tp")).is_err());
    assert!(view.set_enabled(&id("tp"), true).is_err());
    // Dropping the view must not write the ledger either.
    drop(view);
    assert_eq!(
        fs::read(&ledger).unwrap(),
        before,
        "dropping the view touched the ledger"
    );

    // The full catalog opened afterwards still sees the running plugin as active and
    // flags it as a crash suspect: the read-only view did not weaken crash detection.
    let reopened = env.open(true);
    assert_eq!(status_of(&reopened, "tp"), PluginStatus::NeedsConfirmation);
}

/// The read-only *scanning* catalog behind `plugin list` and `plugin scan` shows the real
/// entries — including their statuses, read from the ledger — but never recovers or
/// rewrites that ledger: crash recovery belongs to the managing subcommands alone
/// (final review Fix 2).
#[test]
fn a_read_only_scanning_catalog_lists_without_touching_the_ledger() {
    let env = Env::new();
    // The app is running right now: a third-party plugin is active in the ledger.
    let ledger = env.dir.path().join("state/plugins-state.json");
    fs::create_dir_all(ledger.parent().unwrap()).unwrap();
    let raw = br#"{"active": ["tp"], "enabled": ["tp"]}"#;
    fs::write(&ledger, raw).unwrap();

    let view =
        FolderCatalog::open_read_only_scanning(env.config(true), Box::new(env.scanner.clone()));
    // It scans the folders, so both bundles are listed, with the enabled set from the
    // ledger applied — tp is enabled, fp has never been installed.
    assert_eq!(view.list().len(), 2);
    assert_eq!(status_of(&view, "tp"), PluginStatus::Enabled);
    assert_eq!(status_of(&view, "fp"), PluginStatus::Available);
    // `plugin scan` works on it: folders are re-read, new files show up.
    fs::write(env.dir.path().join("third/late.clap"), b"x").unwrap();
    let rescanned = view.rescan().unwrap();
    assert!(rescanned.iter().any(|p| matches!(
        &p.status,
        PluginStatus::Broken { reason } if reason.contains("late.clap")
    )));
    // Managing operations stay refused: this catalog never writes anything.
    assert!(view.install(&id("fp")).is_err());
    assert!(view.uninstall(&id("fp")).is_err());
    assert!(view.set_enabled(&id("fp"), true).is_err());
    assert_eq!(
        fs::read(&ledger).unwrap(),
        raw,
        "opening, scanning or dropping the view touched the ledger"
    );
    drop(view);
    assert_eq!(fs::read(&ledger).unwrap(), raw, "dropping the view wrote");

    // The managing catalog opened afterwards still recovers the ledger as before: active
    // becomes a crash suspect, which is what arms the confirmation gate.
    let managed = env.open(true);
    assert_eq!(status_of(&managed, "tp"), PluginStatus::NeedsConfirmation);
}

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
    let ledger: serde_json::Value =
        serde_json::from_slice(&fs::read(env.dir.path().join("state/plugins-state.json")).unwrap())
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
    let status = |plugin: &str| {
        list.iter()
            .find(|p| p.id.0 == plugin)
            .unwrap()
            .status
            .clone()
    };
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
    let ledger: serde_json::Value =
        serde_json::from_slice(&fs::read(env.dir.path().join("state/plugins-state.json")).unwrap())
            .unwrap();
    assert_eq!(ledger["active"], serde_json::json!([]), "{ledger}");
    assert_eq!(ledger["owners"], serde_json::json!({}), "{ledger}");
    let leases = env.dir.path().join("state/plugins-state.leases");
    assert_eq!(
        fs::read_dir(leases).unwrap().count(),
        0,
        "a lease file was left behind"
    );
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

/// The ledger claim is what makes a crash detectable, so a third-party plugin whose claim
/// cannot be recorded must not load; first-party plugins never need a claim.
#[cfg(unix)]
#[test]
fn a_third_party_plugin_whose_claim_cannot_be_recorded_does_not_load() {
    use std::os::unix::fs::PermissionsExt;

    let env = Env::new();
    let catalog = env.open(true);
    catalog.set_enabled(&id("tp"), true).unwrap();
    catalog.install(&id("fp")).unwrap();
    catalog.set_enabled(&id("fp"), true).unwrap();

    // The state folder stops accepting writes: the claim cannot be saved.
    let state_dir = env.dir.path().join("state");
    fs::set_permissions(&state_dir, fs::Permissions::from_mode(0o555)).unwrap();
    let third = catalog.locate(&id("tp"));
    let first = catalog.locate(&id("fp"));
    fs::set_permissions(&state_dir, fs::Permissions::from_mode(0o755)).unwrap();

    match third {
        Err(LocateError::Unusable { id, reason }) => {
            assert_eq!(id.0, "tp");
            assert!(reason.contains("crash"), "{reason}");
        }
        other => panic!("expected the load to be refused, got {other:?}"),
    }
    assert!(first.is_ok(), "first-party plugins keep loading: {first:?}");
}

/// A process killed before it claimed anything leaves its lease file; the next managing
/// open sweeps it, but never a lease somebody still holds.
#[test]
fn opening_a_catalog_sweeps_stale_lease_files_but_not_held_ones() {
    let env = Env::new();
    let running = env.open(true);
    let leases = env.dir.path().join("state/plugins-state.leases");
    let held: Vec<_> = fs::read_dir(&leases)
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    assert_eq!(held.len(), 1);
    let stale = leases.join("1234-abcd-0");
    fs::write(&stale, b"pid 1234").unwrap();

    let second = env.open(true);

    assert!(!stale.exists(), "the stale lease file was not swept");
    assert!(held[0].exists(), "a held lease was swept");
    let own = fs::read_dir(&leases).unwrap().count();
    assert_eq!(own, 2, "the new catalog keeps its own lease");
    drop((running, second));
}

/// Reports version 2.0.0 for a file whose content ends in `v2`, 1.0.0 otherwise.
struct ByContent;

impl BundleScanner for ByContent {
    fn scan(&self, bundle: &Path) -> Result<Vec<ScannedPlugin>, ScanError> {
        let bytes = fs::read(bundle).map_err(|e| ScanError(e.to_string()))?;
        let version = if bytes.ends_with(b"v2") {
            "2.0.0"
        } else {
            "1.0.0"
        };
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
    fs::write(
        bundled.join("manifest.json"),
        serde_json::to_vec(&manifest).unwrap(),
    )
    .unwrap();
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
    assert_eq!(
        after.status,
        PluginStatus::Enabled,
        "the installed copy still shows"
    );
    assert_eq!(after.version, "1.0.0");
    assert_eq!(after.update_available.as_deref(), Some("2.0.0"));

    catalog.install(&id("fp")).unwrap(); // the upgrade
    let upgraded = catalog.list().into_iter().find(|p| p.id.0 == "fp").unwrap();
    assert_eq!(upgraded.version, "2.0.0");
    assert_eq!(upgraded.update_available, None);
    assert_eq!(
        upgraded.status,
        PluginStatus::Enabled,
        "an upgrade keeps the plugin enabled"
    );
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

/// A scanner whose calls wait for each other: a scan returns only when `SCAN_PARALLELISM - 1`
/// others are inside `scan` at the same time. It records the peak number of concurrent scans.
/// A serial catalog gets no peers and every scan fails after the (generous) deadline; a catalog
/// without a bound lets more than the limit in at once and fails the peak assertion.
struct Rendezvous {
    gate: Mutex<(usize, u64)>, // (waiting, generation)
    changed: Condvar,
    in_flight: AtomicUsize,
    peak: AtomicUsize,
}

impl Rendezvous {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            gate: Mutex::new((0, 0)),
            changed: Condvar::new(),
            in_flight: AtomicUsize::new(0),
            peak: AtomicUsize::new(0),
        })
    }
}

struct Shared(Arc<Rendezvous>);

impl BundleScanner for Shared {
    fn scan(&self, bundle: &Path) -> Result<Vec<ScannedPlugin>, ScanError> {
        let me = &self.0;
        let now = me.in_flight.fetch_add(1, Ordering::SeqCst) + 1;
        me.peak.fetch_max(now, Ordering::SeqCst);
        let released = {
            let mut gate = me.gate.lock().unwrap();
            gate.0 += 1;
            if gate.0 == SCAN_PARALLELISM {
                gate.0 = 0;
                gate.1 += 1;
                me.changed.notify_all();
                true
            } else {
                let generation = gate.1;
                let (_gate, timeout) = me
                    .changed
                    .wait_timeout_while(gate, Duration::from_secs(3), |g| g.1 == generation)
                    .unwrap();
                !timeout.timed_out()
            }
        };
        me.in_flight.fetch_sub(1, Ordering::SeqCst);
        if released {
            let stem = bundle.file_stem().unwrap().to_string_lossy().into_owned();
            Ok(vec![plugin(&stem)])
        } else {
            Err(ScanError("no other scan ran at the same time".into()))
        }
    }
}

/// Review finding M5 / Review Focus 4: many bundles must not be scanned one after the other.
#[test]
fn scans_run_in_parallel_up_to_the_limit() {
    let dir = tempfile::tempdir().unwrap();
    let third = dir.path().join("third");
    fs::create_dir_all(&third).unwrap();
    for n in 0..(2 * SCAN_PARALLELISM) {
        fs::write(third.join(format!("p{n}.clap")), b"x").unwrap();
    }
    let config = CatalogConfig {
        bundled_dir: dir.path().join("bundled"),
        dirs: PluginDirs {
            managed: dir.path().join("managed"),
            state_file: dir.path().join("state/plugins-state.json"),
            third_party: vec![third],
        },
        allow_third_party: true,
    };
    let scanner = Rendezvous::new();
    let catalog = FolderCatalog::open(config, Box::new(Shared(Arc::clone(&scanner)))).unwrap();

    let list = catalog.list();
    assert_eq!(list.len(), 2 * SCAN_PARALLELISM, "{list:?}");
    assert!(
        list.iter().all(|p| p.status == PluginStatus::Disabled),
        "a scan failed because no peer was running beside it: {list:?}"
    );
    assert_eq!(
        scanner.peak.load(Ordering::SeqCst),
        SCAN_PARALLELISM,
        "more (or fewer) scans ran at once than the limit"
    );
}

/// Counts the scans that overlap. Each scan stays in flight for a short fixed time so that
/// scans started together really are concurrent; the test asserts on the counter, not on time.
struct Overlap {
    in_flight: Arc<AtomicUsize>,
    peak: Arc<AtomicUsize>,
}

impl BundleScanner for Overlap {
    fn scan(&self, bundle: &Path) -> Result<Vec<ScannedPlugin>, ScanError> {
        let now = self.in_flight.fetch_add(1, Ordering::SeqCst) + 1;
        self.peak.fetch_max(now, Ordering::SeqCst);
        std::thread::sleep(Duration::from_millis(50));
        self.in_flight.fetch_sub(1, Ordering::SeqCst);
        let stem = bundle.file_stem().unwrap().to_string_lossy().into_owned();
        Ok(vec![plugin(&stem)])
    }
}

/// Review finding M5: N hung bundles must not start N helper processes at once.
#[test]
fn no_more_scans_run_at_once_than_the_limit() {
    let dir = tempfile::tempdir().unwrap();
    let third = dir.path().join("third");
    fs::create_dir_all(&third).unwrap();
    for n in 0..16 {
        fs::write(third.join(format!("p{n}.clap")), b"x").unwrap();
    }
    let config = CatalogConfig {
        bundled_dir: dir.path().join("bundled"),
        dirs: PluginDirs {
            managed: dir.path().join("managed"),
            state_file: dir.path().join("state/plugins-state.json"),
            third_party: vec![third],
        },
        allow_third_party: true,
    };
    let in_flight = Arc::new(AtomicUsize::new(0));
    let peak = Arc::new(AtomicUsize::new(0));
    let scanner = Overlap {
        in_flight: Arc::clone(&in_flight),
        peak: Arc::clone(&peak),
    };
    let catalog = FolderCatalog::open(config, Box::new(scanner)).unwrap();

    assert_eq!(catalog.list().len(), 16);
    let peak = peak.load(Ordering::SeqCst);
    assert!(peak <= SCAN_PARALLELISM, "{peak} scans ran at once");
    assert!(peak >= 2, "the scans did not overlap at all (peak {peak})");
}

fn ledger(env: &Env) -> serde_json::Value {
    serde_json::from_slice(&fs::read(env.dir.path().join("state/plugins-state.json")).unwrap())
        .unwrap()
}

/// `PluginLocator::locate` is documented as the "about to load" call. This pins what it writes:
/// the crash ledger gets a claim for a third-party plugin that is really handed out, once, and
/// nothing else ever changes it.
#[test]
fn locate_records_a_loaded_third_party_plugin_exactly_once_and_nothing_else() {
    let env = Env::new();
    let catalog = env.open(true);
    catalog.install(&id("fp")).unwrap();
    catalog.set_enabled(&id("fp"), true).unwrap();
    catalog.set_enabled(&id("tp"), true).unwrap();

    // A first-party plugin is verified, not recorded.
    catalog.locate(&id("fp")).unwrap();
    assert_eq!(ledger(&env)["active"], serde_json::json!([]));

    // A plugin that is refused leaves no trace either.
    catalog.set_enabled(&id("tp"), false).unwrap();
    assert!(catalog.locate(&id("tp")).is_err());
    assert_eq!(ledger(&env)["active"], serde_json::json!([]));
    catalog.set_enabled(&id("tp"), true).unwrap();

    // A third-party plugin that is handed out is recorded as loaded ...
    catalog.locate(&id("tp")).unwrap();
    assert_eq!(ledger(&env)["active"], serde_json::json!(["tp"]));
    // ... once: asking again does not write the ledger. (Rewriting identical bytes would not show,
    // so the file is removed and must stay removed.)
    let state_file = env.dir.path().join("state/plugins-state.json");
    fs::remove_file(&state_file).unwrap();
    catalog.locate(&id("tp")).unwrap();
    assert!(!state_file.exists(), "a repeated locate rewrote the ledger");
}

/// A read-only view cannot be used as a loader at all, so it can never claim anything.
#[test]
fn a_read_only_catalog_never_records_a_loaded_plugin() {
    let env = Env::new();
    let managing = env.open(true);
    managing.set_enabled(&id("tp"), true).unwrap();
    drop(managing);
    let view =
        FolderCatalog::open_read_only_scanning(env.config(true), Box::new(env.scanner.clone()));
    assert!(matches!(
        view.locate(&id("tp")),
        Err(LocateError::NotInstalled(_))
    ));
    assert_eq!(ledger(&env)["active"], serde_json::json!([]));
}

//! The catalog with the real scan helper and the real compressor plugin.

#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use infamous_adapter_plugins::{
    BundleScanner, CatalogConfig, FolderCatalog, MANIFEST_FILE, Manifest, ManifestEntry,
    PluginDirs, ProcessScanner, hash_bundle,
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

/// Runs the real `cargo xtask package-plugins --profile dev` into `out`, with `extra`
/// passed through after `--out <out>`.
fn package_into(out: &Path, extra: &[&str]) {
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".to_owned());
    let status = Command::new(cargo)
        .args([
            "run",
            "--quiet",
            "--package",
            "xtask",
            "--",
            "package-plugins",
            "--profile",
            "dev",
            "--out",
        ])
        .arg(out)
        .args(extra)
        .status()
        .unwrap();
    assert!(status.success(), "cargo xtask package-plugins failed");
}

/// The shippable output is the compressor alone: the test fixture — a deliberately
/// misbehaving double whose `fail` knob returns `CLAP_PROCESS_ERROR` — must not be
/// packaged by default, in any folder anyone could ship (final review Fix 3). CI still
/// obtains it through the explicit `--include-test-fixtures` flag.
#[test]
fn the_default_packaging_leaves_the_test_fixture_out() {
    let dir = tempfile::tempdir().unwrap();
    let bundled = dir.path().join("bundled");
    package_into(&bundled, &[]);

    let mut files: Vec<String> = fs::read_dir(&bundled)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    files.sort();
    assert_eq!(
        files,
        vec![
            "infamous-compressor.clap".to_owned(),
            "manifest.json".to_owned()
        ],
        "the default output must hold exactly the shipped bundle and its manifest"
    );
    let manifest = Manifest::read(&bundled).unwrap().expect("manifest.json");
    assert_eq!(manifest.plugins.len(), 1, "{manifest:?}");
    assert_eq!(manifest.plugins[0].file, "infamous-compressor.clap");
    assert_eq!(manifest.plugins[0].id, "com.hai-fai.infamous.compressor");
}

/// Repackaging a folder that an earlier opt-in run filled with the fixture must take the
/// test back out: the shippable folder cannot keep a test just because someone once
/// packaged with the flag (final review Fix 3).
#[test]
fn repackaging_without_the_flag_removes_a_stale_test_fixture() {
    let dir = tempfile::tempdir().unwrap();
    let bundled = dir.path().join("bundled");
    package_into(&bundled, &["--include-test-fixtures"]);
    let fixture = bundled.join("infamous-test-fixture.clap");
    assert!(fixture.exists(), "the opt-in run must have the fixture");

    package_into(&bundled, &[]);
    assert!(
        !fixture.exists(),
        "a stale test fixture survived a default packaging run"
    );
    let manifest = Manifest::read(&bundled).unwrap().expect("manifest.json");
    assert_eq!(manifest.plugins.len(), 1, "{manifest:?}");
    assert_eq!(manifest.plugins[0].file, "infamous-compressor.clap");
}

#[test]
fn the_packed_bundle_is_verified_installed_and_loaded() {
    let dir = tempfile::tempdir().unwrap();
    let bundled = dir.path().join("bundled");

    // Package: the real xtask command copies the built cdylibs and writes manifest.json itself.
    // The fixture is in this run's output only because the flag asks for it explicitly.
    package_into(&bundled, &["--include-test-fixtures"]);

    // The document parses with manifest.rs's own reader and hashes what it recorded.
    let manifest = Manifest::read(&bundled).unwrap().expect("manifest.json");
    assert_eq!(manifest.schema, Manifest::SCHEMA);
    let entry = manifest
        .entry_for_file("infamous-compressor.clap")
        .expect("the compressor is listed");
    assert_eq!(entry.id, "com.hai-fai.infamous.compressor");
    assert_eq!(entry.version, env!("CARGO_PKG_VERSION"));
    assert_eq!(
        entry.sha256,
        hash_bundle(&bundled.join("infamous-compressor.clap")).unwrap()
    );

    // Opening the catalog verifies every bundle (a mismatch is listed Broken) and loads both
    // through the real scan helper.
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
    let listed = catalog.list();
    assert_eq!(listed.len(), 2);
    for info in &listed {
        assert_eq!(info.status, PluginStatus::Available, "{}", info.id.0);
    }

    // Install re-hashes the copy against the manifest before moving it into place.
    let id = PluginId("com.hai-fai.infamous.compressor".into());
    catalog.install(&id).unwrap();
    catalog.set_enabled(&id, true).unwrap();
    let location = catalog.locate(&id).unwrap();
    assert!(location.path.ends_with("managed/infamous-compressor.clap"));

    // Load the installed copy: the helper opens it and reports id and version from inside.
    let scanned = ProcessScanner::new(helper_binary())
        .scan(&location.path)
        .unwrap();
    assert_eq!(scanned[0].id, "com.hai-fai.infamous.compressor");
    assert_eq!(scanned[0].version, env!("CARGO_PKG_VERSION"));
    // The manifest's version is the plugin crate's own, as the bundle reports it from the
    // inside — not whatever version xtask happens to carry (final review L-6).
    assert_eq!(
        entry.version, scanned[0].version,
        "the manifest does not record the plugin crate's version"
    );
}

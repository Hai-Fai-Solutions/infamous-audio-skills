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

//! Packaging the first-party plugins as verified `.clap` bundles.
//!
//! `xtask` may not depend on any workspace crate, so the manifest structure is mirrored here
//! instead of imported; the round-trip test in `real_helper.rs` parses the output with the
//! catalog's own reader, so a field that drifts here turns that test red.
//!
//! The default output is the shippable set only ([`SHIPPED`]); the deliberately
//! misbehaving test fixture ([`TEST_FIXTURES`]) is added only with the explicit
//! `--include-test-fixtures` flag that CI's `plugin-validate` task passes, so no release
//! packaging ever ships a test (final review Fix 3).

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// Name of the manifest file; `manifest.rs` calls the same name `MANIFEST_FILE`.
const MANIFEST_FILE: &str = "manifest.json";

/// Format version of the manifest; `Manifest::SCHEMA` in the catalog.
const SCHEMA: u32 = 1;

/// One first-party plugin: its workspace package, bundle file name and CLAP id.
struct FirstPartyPlugin {
    package: &'static str,
    file: &'static str,
    id: &'static str,
}

/// The plugins that ship: the default `package-plugins` output, and the only bundles a
/// shippable folder ever holds.
const SHIPPED: &[FirstPartyPlugin] = &[FirstPartyPlugin {
    package: "infamous-plugin-compressor",
    file: "infamous-compressor.clap",
    id: "com.hai-fai.infamous.compressor",
}];

/// The test fixture (see `plugins/test-fixture`): deliberately misbehaving — it returns
/// `CLAP_PROCESS_ERROR` and floods the event buffer — so it is never packaged by default.
/// Only `--include-test-fixtures` adds it, which is how CI's `plugin-validate` task still
/// gets it: packaged for validation, never part of a shippable output.
const TEST_FIXTURES: &[FirstPartyPlugin] = &[FirstPartyPlugin {
    package: "infamous-plugin-fixture",
    file: "infamous-test-fixture.clap",
    id: "com.hai-fai.infamous.test-fixture",
}];

/// What one packaging run produces: the shipped plugins, plus the fixtures when the caller
/// asked for them explicitly.
fn selected(include_test_fixtures: bool) -> Vec<&'static FirstPartyPlugin> {
    let mut plugins: Vec<&'static FirstPartyPlugin> = SHIPPED.iter().collect();
    if include_test_fixtures {
        plugins.extend(TEST_FIXTURES);
    }
    plugins
}

/// One bundle in the manifest. The field names mirror `ManifestEntry` in `manifest.rs`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct ManifestEntry {
    file: String,
    sha256: String,
    id: String,
    version: String,
}

/// The manifest of a plugin folder. The field names mirror `Manifest` in `manifest.rs`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Manifest {
    schema: u32,
    plugins: Vec<ManifestEntry>,
}

/// Lower-case hex SHA-256, the encoding `manifest.rs` records and `hash_bundle` recomputes.
fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    hasher
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// SHA-256 of a bundle file as lower-case hex; `hash_bundle` produces this for a plain file.
fn file_sha256(path: &Path) -> io::Result<String> {
    Ok(sha256_hex(&fs::read(path)?))
}

/// Copies the built library to `out_dir/file_name`, overwriting an earlier bundle. The output
/// is always one flat file: `hash_bundle` also verifies a macOS bundle directory, but
/// packaging never creates one — the hosts load the renamed library directly.
fn copy_bundle(source: &Path, out_dir: &Path, file_name: &str) -> io::Result<PathBuf> {
    fs::create_dir_all(out_dir)?;
    let bundle = out_dir.join(file_name);
    fs::copy(source, &bundle)?;
    Ok(bundle)
}

/// Writes `dir/manifest.json` as pretty JSON, the document `Manifest::read` parses. The whole
/// manifest is rewritten: it describes exactly the set this run packaged.
fn write_manifest(dir: &Path, manifest: &Manifest) -> Result<(), String> {
    let json = serde_json::to_vec_pretty(manifest).map_err(|error| error.to_string())?;
    fs::write(dir.join(MANIFEST_FILE), json)
        .map_err(|error| format!("cannot write manifest.json: {error}"))
}

/// Builds the `cdylib` of every selected plugin with `profile` and returns package name to
/// built shared library, read from cargo's `--message-format=json` artifact stream.
fn build_libraries(
    profile: &str,
    plugins: &[&FirstPartyPlugin],
) -> Result<BTreeMap<String, PathBuf>, String> {
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".to_owned());
    let mut command = Command::new(cargo);
    command.args([
        "build",
        "--quiet",
        "--message-format=json",
        "--profile",
        profile,
    ]);
    for plugin in plugins {
        command.args(["-p", plugin.package]);
    }
    let output = command
        .output()
        .map_err(|error| format!("cannot run cargo build: {error}"))?;
    if !output.status.success() {
        return Err(format!(
            "building the plugins failed:\n{}",
            String::from_utf8_lossy(&output.stderr)
        ));
    }
    let mut built = BTreeMap::new();
    for line in String::from_utf8_lossy(&output.stdout).lines() {
        let Ok(message) = serde_json::from_str::<serde_json::Value>(line) else {
            continue;
        };
        if message["reason"] != "compiler-artifact" {
            continue;
        }
        let Some(package_id) = message["package_id"].as_str() else {
            continue;
        };
        let Some(library) = message["filenames"].as_array().and_then(|names| {
            names
                .iter()
                .filter_map(|name| name.as_str())
                .map(PathBuf::from)
                .find(|path| {
                    matches!(
                        path.extension().and_then(|ext| ext.to_str()),
                        Some("so" | "dylib" | "dll")
                    )
                })
        }) else {
            continue;
        };
        if let Some(plugin) = plugins.iter().find(|p| package_id.contains(p.package)) {
            built.insert(plugin.package.to_owned(), library);
        }
    }
    for plugin in plugins {
        if !built.contains_key(plugin.package) {
            return Err(format!("cargo reported no library for {}", plugin.package));
        }
    }
    Ok(built)
}

/// The resolved version of every given plugin package, read from `cargo metadata` — the
/// manifest must record the *plugin crate's* version, not xtask's own `CARGO_PKG_VERSION`
/// (final review L-6), which only agrees by accident while the whole workspace shares one
/// version.
fn plugin_versions(
    plugins: &[&FirstPartyPlugin],
) -> Result<BTreeMap<&'static str, String>, String> {
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".to_owned());
    let output = Command::new(cargo)
        .args(["metadata", "--no-deps", "--format-version", "1"])
        .output()
        .map_err(|error| format!("cannot run cargo metadata: {error}"))?;
    if !output.status.success() {
        return Err(format!(
            "cargo metadata failed:\n{}",
            String::from_utf8_lossy(&output.stderr)
        ));
    }
    let metadata: serde_json::Value = serde_json::from_slice(&output.stdout)
        .map_err(|error| format!("cargo metadata did not print JSON: {error}"))?;
    let listed = metadata["packages"].as_array().cloned().unwrap_or_default();
    let mut versions = BTreeMap::new();
    for package in &listed {
        let (Some(name), Some(version)) = (package["name"].as_str(), package["version"].as_str())
        else {
            continue;
        };
        if let Some(plugin) = plugins.iter().find(|p| p.package == name) {
            versions.insert(plugin.package, version.to_owned());
        }
    }
    for plugin in plugins {
        if !versions.contains_key(plugin.package) {
            return Err(format!(
                "cargo metadata does not list the plugin package {}",
                plugin.package
            ));
        }
    }
    Ok(versions)
}

/// Builds every selected plugin, copies each `cdylib` into `out` (next to the built library
/// when `out` is `None`) and (re)writes that folder's `manifest.json`. Returns the bundles.
///
/// With `include_test_fixtures` false — the default — the output contains exactly the
/// [`SHIPPED`] plugins, and any `infamous-test-fixture.clap` an earlier opt-in run left in
/// the folder is removed, so the shippable folder cannot keep a test by accident.
pub fn package_plugins(
    profile: &str,
    out: Option<&Path>,
    include_test_fixtures: bool,
) -> Result<Vec<PathBuf>, String> {
    let plugins = selected(include_test_fixtures);
    let built = build_libraries(profile, &plugins)?;
    let versions = plugin_versions(&plugins)?;
    let out_dir = match out {
        Some(dir) => dir.to_path_buf(),
        None => built
            .values()
            .next()
            .and_then(|path| path.parent())
            .ok_or_else(|| "cargo reported a library outside any folder".to_owned())?
            .to_path_buf(),
    };
    let mut bundles = Vec::with_capacity(plugins.len());
    let mut fresh = Vec::with_capacity(plugins.len());
    for plugin in &plugins {
        let source = built
            .get(plugin.package)
            .ok_or_else(|| format!("{} was not built", plugin.package))?;
        let bundle = copy_bundle(source, &out_dir, plugin.file)
            .map_err(|error| format!("cannot copy {}: {error}", plugin.package))?;
        let sha256 = file_sha256(&bundle)
            .map_err(|error| format!("cannot hash {}: {error}", bundle.display()))?;
        fresh.push(ManifestEntry {
            file: plugin.file.to_owned(),
            sha256,
            id: plugin.id.to_owned(),
            version: versions
                .get(plugin.package)
                .cloned()
                .ok_or_else(|| format!("no resolved version for {}", plugin.package))?,
        });
        bundles.push(bundle);
    }
    if !include_test_fixtures {
        for plugin in TEST_FIXTURES {
            match fs::remove_file(out_dir.join(plugin.file)) {
                Ok(()) => println!("removed {} (tests are never shipped)", plugin.file),
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => {
                    return Err(format!(
                        "cannot remove the test fixture {}: {error}",
                        plugin.file
                    ));
                }
            }
        }
    }
    let manifest = Manifest {
        schema: SCHEMA,
        plugins: fresh,
    };
    write_manifest(&out_dir, &manifest)?;
    Ok(bundles)
}

/// The cargo invocation that builds the scan helper and the CLI into the profile's own folder,
/// next to the bundles `package_plugins` writes there (the CLI's "cargo layout").
pub fn tool_build_args(profile: &str) -> Vec<String> {
    [
        "build",
        "--quiet",
        "--profile",
        profile,
        "-p",
        "infamous-adapter-engine",
        "-p",
        "infamous-cli",
        "--bin",
        "infamous-plugin-scan",
        "--bin",
        "infamous-audio",
    ]
    .iter()
    .map(|arg| (*arg).to_owned())
    .collect()
}

/// Builds the scan helper and the CLI (see [`tool_build_args`]).
pub fn build_tools(profile: &str) -> Result<(), String> {
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".to_owned());
    let output = Command::new(cargo)
        .args(tool_build_args(profile))
        .output()
        .map_err(|error| format!("cannot run cargo build: {error}"))?;
    if output.status.success() {
        Ok(())
    } else {
        Err(format!(
            "building the scan helper and the CLI failed:\n{}",
            String::from_utf8_lossy(&output.stderr)
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The helper and the CLI are built into the same profile folder as the bundles, so the CLI
    /// finds `infamous-plugin-scan` next to itself (review finding M8).
    #[test]
    fn dist_builds_the_scan_helper_and_the_cli_in_the_requested_profile() {
        let args = tool_build_args("release");
        assert_eq!(args[0], "build");
        let joined = args.join(" ");
        assert!(joined.contains("--profile release"), "{joined}");
        assert!(joined.contains("-p infamous-adapter-engine"), "{joined}");
        assert!(joined.contains("-p infamous-cli"), "{joined}");
        assert!(joined.contains("--bin infamous-plugin-scan"), "{joined}");
        assert!(joined.contains("--bin infamous-audio"), "{joined}");
    }

    #[test]
    fn the_default_selection_excludes_the_test_fixtures() {
        let default: Vec<&str> = selected(false).iter().map(|p| p.package).collect();
        assert_eq!(default, vec!["infamous-plugin-compressor"]);
        let with_fixtures: Vec<&str> = selected(true).iter().map(|p| p.package).collect();
        assert_eq!(
            with_fixtures,
            vec!["infamous-plugin-compressor", "infamous-plugin-fixture"]
        );
    }

    /// The manifest records the plugin package's resolved version, read from cargo rather
    /// than from xtask's own `CARGO_PKG_VERSION`. The values agree today only because the
    /// whole workspace shares one version — which is exactly why the *source* is asserted
    /// here (final review L-6).
    #[test]
    fn the_manifest_version_comes_from_the_plugin_package() {
        let plugins = selected(true);
        let versions = plugin_versions(&plugins).unwrap();
        let inherited = workspace_inherited_version();
        for plugin in &plugins {
            assert_eq!(
                versions.get(plugin.package),
                Some(&inherited),
                "{} must be versioned as its own crate, not by xtask",
                plugin.package
            );
        }
    }

    /// The workspace version every plugin crate inherits (`version.workspace = true`).
    fn workspace_inherited_version() -> String {
        include_str!("../../Cargo.toml")
            .lines()
            .find_map(|line| {
                let line = line.trim_start();
                line.strip_prefix("version = \"")?.strip_suffix('"')
            })
            .expect("the workspace manifest declares a version")
            .to_owned()
    }

    #[test]
    fn the_manifest_uses_exactly_the_fields_the_catalog_parses() {
        let dir = tempfile::tempdir().unwrap();
        let entry = ManifestEntry {
            file: "infamous-compressor.clap".into(),
            sha256: "ba7816bf".into(),
            id: "com.hai-fai.infamous.compressor".into(),
            version: env!("CARGO_PKG_VERSION").into(),
        };
        let manifest = Manifest {
            schema: SCHEMA,
            plugins: vec![entry],
        };
        write_manifest(dir.path(), &manifest).unwrap();
        let path = dir.path().join(MANIFEST_FILE);
        let raw: serde_json::Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
        let mut top: Vec<String> = raw.as_object().unwrap().keys().cloned().collect();
        top.sort();
        assert_eq!(top, vec!["plugins", "schema"]);
        assert_eq!(raw["schema"], 1);
        let bundle = raw["plugins"].as_array().unwrap()[0].as_object().unwrap();
        let mut fields: Vec<String> = bundle.keys().cloned().collect();
        fields.sort();
        assert_eq!(fields, vec!["file", "id", "sha256", "version"]);
    }

    #[test]
    fn a_built_library_is_copied_as_a_clap_file() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("libinfamous_compressor.so");
        fs::write(&source, b"library bytes").unwrap();
        let out = dir.path().join("bundles");
        let bundle = copy_bundle(&source, &out, "infamous-compressor.clap").unwrap();
        assert_eq!(
            bundle.file_name().unwrap().to_str().unwrap(),
            "infamous-compressor.clap"
        );
        assert_eq!(fs::read(&bundle).unwrap(), b"library bytes");
    }
}

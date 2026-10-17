//! Packaging the first-party plugins as verified `.clap` bundles.
//!
//! `xtask` may not depend on any workspace crate, so the manifest structure is mirrored here
//! instead of imported; the round-trip test in `real_helper.rs` parses the output with the
//! catalog's own reader, so a field that drifts here turns that test red.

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

/// Everything `package-plugins` bundles: the shipped compressor and the test fixture, so CI
/// validates the fixture through the same path as the plugin that ships.
const FIRST_PARTY: &[FirstPartyPlugin] = &[
    FirstPartyPlugin {
        package: "infamous-plugin-compressor",
        file: "infamous-compressor.clap",
        id: "com.hai-fai.infamous.compressor",
    },
    FirstPartyPlugin {
        package: "infamous-plugin-fixture",
        file: "infamous-test-fixture.clap",
        id: "com.hai-fai.infamous.test-fixture",
    },
];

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

/// Builds the `cdylib` of every first-party plugin with `profile` and returns package name to
/// built shared library, read from cargo's `--message-format=json` artifact stream.
fn build_libraries(profile: &str) -> Result<BTreeMap<String, PathBuf>, String> {
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".to_owned());
    let mut command = Command::new(cargo);
    command.args([
        "build",
        "--quiet",
        "--message-format=json",
        "--profile",
        profile,
    ]);
    for plugin in FIRST_PARTY {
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
        if let Some(plugin) = FIRST_PARTY.iter().find(|p| package_id.contains(p.package)) {
            built.insert(plugin.package.to_owned(), library);
        }
    }
    for plugin in FIRST_PARTY {
        if !built.contains_key(plugin.package) {
            return Err(format!("cargo reported no library for {}", plugin.package));
        }
    }
    Ok(built)
}

/// Builds every first-party plugin, copies each `cdylib` into `out` (next to the built library
/// when `out` is `None`) and (re)writes that folder's `manifest.json`. Returns the bundles.
pub fn package_plugins(profile: &str, out: Option<&Path>) -> Result<Vec<PathBuf>, String> {
    let built = build_libraries(profile)?;
    let out_dir = match out {
        Some(dir) => dir.to_path_buf(),
        None => built
            .values()
            .next()
            .and_then(|path| path.parent())
            .ok_or_else(|| "cargo reported a library outside any folder".to_owned())?
            .to_path_buf(),
    };
    let mut bundles = Vec::with_capacity(FIRST_PARTY.len());
    let mut fresh = Vec::with_capacity(FIRST_PARTY.len());
    for plugin in FIRST_PARTY {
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
            version: env!("CARGO_PKG_VERSION").to_owned(),
        });
        bundles.push(bundle);
    }
    let manifest = Manifest {
        schema: SCHEMA,
        plugins: fresh,
    };
    write_manifest(&out_dir, &manifest)?;
    Ok(bundles)
}

#[cfg(test)]
mod tests {
    use super::*;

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

# Task 20 — Package first-party plugins as verified `.clap` bundles

> This is Task 20 of the plugin SDK plan. Tasks run test-first, in order. Global constraints,
> design decisions, review focus and the file structure live in
> [`shared-constraints.md`](shared-constraints.md); the index and the orchestrator prompt are
> [`README.md`](README.md).

### Task 20: Package first-party plugins as verified `.clap` bundles

**Files:**
- Create: `xtask/src/package.rs`
- Modify: `xtask/src/main.rs`, `xtask/Cargo.toml`, `crates/adapters/plugins/src/manifest.rs`,
  `crates/adapters/plugins/tests/real_helper.rs`

**Interfaces:**
- Consumes: the `cdylib` artifacts of `infamous-plugin-compressor` and `infamous-plugin-fixture`
  (Tasks 7 and 8, `crate-type = ["cdylib", "rlib"]`); the schema of
  `crates/adapters/plugins/src/manifest.rs` (`MANIFEST_FILE`, `Manifest { schema: u32, plugins:
  Vec<ManifestEntry> }`, `ManifestEntry { file, sha256, id, version: String }`, `hash_bundle`);
  `serde` (derive), `serde_json`, `sha2 = "0.10"` and `tempfile` — all already workspace
  dependencies from Tasks 5 and 10, so this task adds **no** dependency (`blake3 = "1"` is a
  workspace dependency too and is deliberately not used here, below); cargo's
  `--message-format=json` artifact stream.
- Produces (`xtask`):
  - CLI: `cargo xtask package-plugins [--profile <name>] [--out <dir>]` — default profile
    `release`, default output the folder cargo built into (`target/release`).
  - `package_plugins(profile: &str, out: Option<&Path>) -> Result<Vec<PathBuf>, String>`:
    builds `FIRST_PARTY`, copies each library to `<out>/<file>`, writes `manifest.json`
    beside the bundles, returns the bundle paths.
  - `FIRST_PARTY: &[FirstPartyPlugin]` where `FirstPartyPlugin { package, file, id: &'static
    str }`: the compressor (`infamous-compressor.clap`, `com.hai-fai.infamous.compressor`)
    and the fixture (`infamous-test-fixture.clap`, `com.hai-fai.infamous.test-fixture`).
  - Private mirror of the catalog's types: `Manifest`, `ManifestEntry`, `SCHEMA: u32 = 1`,
    `MANIFEST_FILE: &str = "manifest.json"`, `sha256_hex`, `file_sha256`, `copy_bundle`,
    `write_manifest`, `build_libraries`.

**The manifest document.** `manifest.rs` parses exactly this: a top-level object with `schema`
(an integer; `Manifest::SCHEMA` is `1`) and `plugins`, an array of objects with the four string
fields `file`, `sha256`, `id` and `version` — it reads nothing else. `sha256` is lower-case hex
**SHA-256**: `hash_bundle` computes SHA-256 through `sha2` and pins the SHA-256 of `abc` in its
own test. The review's G5 says "BLAKE3", but a BLAKE3 value would not be what `verify`
recomputes, so the writer records what the verifier computes; `blake3` needs no adding — it is
already in the root `Cargo.toml` — it just is not the manifest's hash. `version` is
`CARGO_PKG_VERSION`: the plugins use `version.workspace = true` and report that same value from
their CLAP descriptor. The manifest is rewritten wholesale each run: it describes exactly the
set that run packaged.

**The bundle form.** One flat file `<name>.clap` on every platform: the renamed `cdylib` cargo
built. `manifest.rs` also verifies the macOS bundle-directory form (it hashes a directory in
sorted path order) and `bundles_in` accepts a directory whose name ends in `.clap`, but
packaging never creates one — `clack-host` and `clap-validator` load the renamed library
directly, exactly as the existing tests already do.

**Why `xtask` mirrors the schema.** `Layer::Tool` may not depend on any workspace crate
(`xtask/src/arch.rs`), so `xtask` cannot import `Manifest` from the adapter. The drift guard is
the round-trip test of Step 1: it runs the real command and lets the catalog's own
`Manifest::read` parse the output — a renamed or missing field turns that test red. The fixture
is packaged too ("Never shipped" only limits what an application ships, a distribution decision
in sub-project 10); it gives Task 21 a bundle built by the same path.

- [ ] **Step 1: Write the failing tests**

Create `xtask/src/package.rs` with only its test module (the items it names arrive in Step 3),
add `mod package;` under `mod arch;` in `xtask/src/main.rs`, and in `xtask/Cargo.toml` add
`serde.workspace = true` and `sha2.workspace = true` to `[dependencies]` (it currently holds
only `serde_json`) plus this new section:

```toml
[dev-dependencies]
tempfile.workspace = true
```

`xtask/src/package.rs`:

```rust
//! Packaging the first-party plugins as verified `.clap` bundles.
//!
//! `xtask` may not depend on any workspace crate, so the manifest structure is mirrored here
//! instead of imported; the round-trip test in `real_helper.rs` parses the output with the
//! catalog's own reader, so a field that drifts here turns that test red.

use std::fs;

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
        let manifest = Manifest { schema: SCHEMA, plugins: vec![entry] };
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
```

Then add the round trip to `crates/adapters/plugins/tests/real_helper.rs`: package with the new
command, then let the catalog verify the hash, install the bundle and load it.

```rust
#[test]
fn the_packed_bundle_is_verified_installed_and_loaded() {
    let dir = tempfile::tempdir().unwrap();
    let bundled = dir.path().join("bundled");

    // Package: the real xtask command copies the built cdylibs and writes manifest.json itself.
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
        .arg(&bundled)
        .status()
        .unwrap();
    assert!(status.success(), "cargo xtask package-plugins failed");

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
    let scanned = ProcessScanner::new(helper_binary()).scan(&location.path).unwrap();
    assert_eq!(scanned[0].id, "com.hai-fai.infamous.compressor");
    assert_eq!(scanned[0].version, env!("CARGO_PKG_VERSION"));
}
```

- [ ] **Step 2: Run to verify failure**

Run: `cargo test -p xtask`
Expected: FAIL to compile — the test module names `copy_bundle`, `write_manifest`,
`ManifestEntry`, `Manifest` and `SCHEMA`, none of which exist yet.

Run: `cargo test -p infamous-adapter-plugins --test real_helper`
Expected: FAIL — the new test runs `cargo run --quiet --package xtask -- package-plugins ...`,
`xtask` has no such subcommand, prints its usage and exits 2, so `assert!(status.success())`
fails. The file's two existing tests keep passing.

- [ ] **Step 3: Implement**

Give `xtask/src/package.rs` the following contents **above** the `#[cfg(test)] mod tests` from
Step 1 (the tests stay unchanged at the bottom):

```rust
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
    hasher.finalize().iter().map(|byte| format!("{byte:02x}")).collect()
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
    command.args(["build", "--quiet", "--message-format=json", "--profile", profile]);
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
    let manifest = Manifest { schema: SCHEMA, plugins: fresh };
    write_manifest(&out_dir, &manifest)?;
    Ok(bundles)
}
```

In `xtask/src/main.rs`: add `mod package;` under `mod arch;` and `use std::path::PathBuf;`.
In `main`, add the arm `Some("package-plugins") => run_package_plugins(),` after the
`arch-check` arm, and add the usage line

```rust
            eprintln!("       cargo xtask package-plugins [--profile <name>] [--out <dir>]");
```

after `eprintln!("usage: cargo xtask arch-check");`. Then add the two new functions:

```rust
fn package_options() -> Result<(String, Option<PathBuf>), String> {
    let args: Vec<String> = std::env::args().skip(2).collect();
    let mut profile = String::from("release");
    let mut out: Option<PathBuf> = None;
    let mut rest = args.as_slice();
    while let Some((flag, tail)) = rest.split_first() {
        match flag.as_str() {
            "--profile" => {
                let (value, next) = tail
                    .split_first()
                    .ok_or_else(|| "--profile needs a value".to_owned())?;
                profile = value.clone();
                rest = next;
            }
            "--out" => {
                let (value, next) = tail
                    .split_first()
                    .ok_or_else(|| "--out needs a value".to_owned())?;
                out = Some(PathBuf::from(value));
                rest = next;
            }
            other => return Err(format!("unknown argument {other}")),
        }
    }
    Ok((profile, out))
}

fn run_package_plugins() -> ExitCode {
    let (profile, out) = match package_options() {
        Ok(options) => options,
        Err(error) => {
            eprintln!("package-plugins: {error}");
            eprintln!("usage: cargo xtask package-plugins [--profile <name>] [--out <dir>]");
            return ExitCode::from(2);
        }
    };
    match package::package_plugins(&profile, out.as_deref()) {
        Ok(bundles) => {
            for bundle in &bundles {
                println!("packaged {}", bundle.display());
            }
            if let Some(dir) = bundles.first().and_then(|bundle| bundle.parent()) {
                println!("wrote {}/manifest.json", dir.display());
            }
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("package-plugins: {error}");
            ExitCode::FAILURE
        }
    }
}
```

`manifest.rs`'s module doc names `cargo xtask bundle`, a command that does not exist. Replace
the first three doc lines of `crates/adapters/plugins/src/manifest.rs`:

```rust
//! `cargo xtask package-plugins` writes it next to the bundles. The catalog installs and loads
//! a first-party plugin only when the file still has the recorded hash. (Signing the manifest is
//! part of plugin distribution, sub-project 10.)
```

- [ ] **Step 4: Run to verify they pass**

Run: `cargo test -p xtask && cargo test -p infamous-adapter-plugins --test real_helper`
Expected: PASS — the `xtask` unit tests, and the round trip: package → the catalog verifies the
manifest hash → install re-hashes the copy → the helper loads the installed bundle and reports
the id and version the manifest recorded.

- [ ] **Step 5: Lint and commit**

Run: `cargo clippy --workspace --all-targets --all-features -- -D warnings`, then
`cargo fmt --all --check`, then `cargo xtask arch-check`.
Expected: clean.

```bash
git add xtask crates/adapters/plugins
git commit -m "feat(plugins): package first-party plugins as verified .clap bundles"
```

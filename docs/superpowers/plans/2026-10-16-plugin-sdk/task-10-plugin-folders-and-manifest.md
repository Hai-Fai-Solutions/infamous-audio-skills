# Task 10 — Plugin folders, the manifest, and the scan trait

> This is Task 10 of the plugin SDK plan. Tasks run test-first, in order. Global constraints,
> design decisions, review focus and the file structure live in
> [`shared-constraints.md`](shared-constraints.md); the index and the orchestrator prompt are
> [`README.md`](README.md).

### Task 10: plugin folders, the manifest, and the scan trait

**Files:**
- Create: `crates/adapters/plugins/Cargo.toml`, `src/lib.rs`, `src/layout.rs`, `src/manifest.rs`,
  `src/scanner.rs`
- Modify: `Cargo.toml` (workspace member, workspace dependency, `sha2 = "0.10"`)

**Interfaces:**
- Consumes: `serde` (derive), `serde_json`, `sha2 = "0.10"`, `thiserror = "2"`, `tracing`;
  `tempfile` as a dev-dependency.
- Produces (`infamous-adapter-plugins`):
  - `PluginDirs { managed: PathBuf, state_file: PathBuf, third_party: Vec<PathBuf> }`;
    `PluginDirs::for_os(os: &str, home: &Path, xdg_data_home: Option<&Path>, xdg_config_home:
    Option<&Path>) -> Self`.
  - `MANIFEST_FILE: &str = "manifest.json"`; `ManifestEntry { file, sha256, id, version: String }`;
    `Manifest { schema: u32, plugins: Vec<ManifestEntry> }` with `Manifest::SCHEMA: u32 = 1`,
    `Manifest::read(dir: &Path) -> io::Result<Option<Manifest>>`, `entry_for_file(&str)`,
    `entry_for_id(&str)`; `hash_bundle(path: &Path) -> io::Result<String>`.
  - `trait BundleScanner: Send + Sync { fn scan(&self, bundle: &Path) -> Result<Vec<ScannedPlugin>,
    ScanError>; }`; `ScanError(pub String)`; `ScannedPlugin { id, name, vendor, version: String,
    description: Option<String>, features: Vec<String> }`; `ScanReport { schema: u32, plugins:
    Vec<ScannedPlugin> }` with `ScanReport::SCHEMA: u32 = 1`;
    `parse_report(json: &[u8]) -> Result<Vec<ScannedPlugin>, ScanError>`.

`crates/adapters/plugins` owns everything about *finding* plugins: it never loads one, it asks a
`BundleScanner`, and in Task 12 that in-process trait becomes an out-of-process helper.

**Where plugins live** (`layout.rs`). One struct, two platforms, every path passed in so tests
never read the real environment. On Linux the managed folder is under `$XDG_DATA_HOME` (else
`~/.local/share`) and the state file under `$XDG_CONFIG_HOME` (else `~/.config`); third-party
folders are `~/.clap`, `/usr/lib/clap`, `/usr/local/lib/clap`. On macOS both files live under
`~/Library/Application Support/infamous-audio`, with third-party folders
`~/Library/Audio/Plug-Ins/CLAP` and `/Library/Audio/Plug-Ins/CLAP`.

**First-party verification** (`manifest.rs`). `cargo xtask bundle` (Task 20) writes `manifest.json`
next to the shipped bundles; each entry records file name, SHA-256, CLAP id and version, and
`hash_bundle` covers a file or a whole bundle directory. A first-party bundle that is unlisted or
hash-mismatched is reported `Broken` by Task 11 and never loaded; the hash is SHA-256 via `sha2`,
pinned by `shared-constraints.md`.

- [ ] **Step 1: Write the failing tests**

Add the crate to the root `Cargo.toml`: `"crates/adapters/plugins",` after
`"crates/adapters/engine",` and `infamous-adapter-plugins = { path = "crates/adapters/plugins" }`
after `infamous-adapter-engine`, plus `sha2 = "0.10"` between `rtrb` and `serde`.

Create `crates/adapters/plugins/Cargo.toml`:

```toml
[package]
name = "infamous-adapter-plugins"
description = "Plugin catalog adapter: plugin folders, install, enable and disable, crash list."
version.workspace = true
edition.workspace = true
rust-version.workspace = true
license.workspace = true
publish.workspace = true

[dependencies]
infamous-application.workspace = true
infamous-domain.workspace = true
serde.workspace = true
serde_json.workspace = true
sha2.workspace = true
thiserror.workspace = true
tracing.workspace = true

[dev-dependencies]
tempfile.workspace = true

[lints]
workspace = true
```

Create `crates/adapters/plugins/src/lib.rs`, declaring only this task's three modules:

```rust
//! Plugin catalog adapter: finds plugin bundles, verifies first-party ones, installs, enables and
//! disables them, and keeps the crash list.

mod layout;
mod manifest;
mod scanner;

pub use layout::PluginDirs;
pub use manifest::{MANIFEST_FILE, Manifest, ManifestEntry, hash_bundle};
pub use scanner::{BundleScanner, ScanError, ScanReport, ScannedPlugin, parse_report};
```

Create `crates/adapters/plugins/src/layout.rs` with only its test module:

```rust
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn linux_defaults_follow_the_xdg_base_directories() {
        let dirs = PluginDirs::for_os("linux", Path::new("/home/u"), None, None);
        assert_eq!(
            dirs.managed,
            Path::new("/home/u/.local/share/infamous-audio/plugins")
        );
        assert_eq!(
            dirs.state_file,
            Path::new("/home/u/.config/infamous-audio/plugins-state.json")
        );
        assert_eq!(dirs.third_party[0], Path::new("/home/u/.clap"));
        assert!(dirs.third_party.contains(&PathBuf::from("/usr/lib/clap")));
    }

    #[test]
    fn linux_honours_absolute_xdg_values_only() {
        let home = Path::new("/home/u");
        let dirs = PluginDirs::for_os(
            "linux",
            home,
            Some(Path::new("/data")),
            Some(Path::new("relative")),
        );
        assert_eq!(dirs.managed, Path::new("/data/infamous-audio/plugins"));
        assert_eq!(
            dirs.state_file,
            Path::new("/home/u/.config/infamous-audio/plugins-state.json")
        );
    }

    #[test]
    fn macos_uses_application_support_and_the_audio_plug_ins_folders() {
        let dirs = PluginDirs::for_os("macos", Path::new("/Users/u"), Some(Path::new("/x")), None);
        assert_eq!(
            dirs.managed,
            Path::new("/Users/u/Library/Application Support/infamous-audio/plugins")
        );
        assert_eq!(
            dirs.third_party,
            vec![
                PathBuf::from("/Users/u/Library/Audio/Plug-Ins/CLAP"),
                PathBuf::from("/Library/Audio/Plug-Ins/CLAP"),
            ]
        );
    }
}
```

Create `crates/adapters/plugins/src/manifest.rs` with only its test module:

```rust
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_hashes_to_its_sha256() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.clap");
        fs::write(&path, b"abc").unwrap();
        assert_eq!(
            hash_bundle(&path).unwrap(),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn a_directory_hash_changes_with_content_and_names() {
        let dir = tempfile::tempdir().unwrap();
        let bundle = dir.path().join("a.clap");
        fs::create_dir_all(bundle.join("Contents/MacOS")).unwrap();
        fs::write(bundle.join("Contents/MacOS/a"), b"binary").unwrap();
        let first = hash_bundle(&bundle).unwrap();
        assert_eq!(first, hash_bundle(&bundle).unwrap());
        fs::write(bundle.join("Contents/MacOS/a"), b"binary2").unwrap();
        assert_ne!(first, hash_bundle(&bundle).unwrap());
    }

    #[test]
    fn the_manifest_round_trips_and_a_missing_one_is_none() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(Manifest::read(dir.path()).unwrap(), None);
        let manifest = Manifest {
            schema: Manifest::SCHEMA,
            plugins: vec![ManifestEntry {
                file: "x.clap".into(),
                sha256: "00".into(),
                id: "com.x".into(),
                version: "1".into(),
            }],
        };
        fs::write(
            dir.path().join(MANIFEST_FILE),
            serde_json::to_vec(&manifest).unwrap(),
        )
        .unwrap();
        let read = Manifest::read(dir.path()).unwrap().unwrap();
        assert_eq!(read, manifest);
        assert_eq!(read.entry_for_file("x.clap").unwrap().id, "com.x");
        assert_eq!(read.entry_for_id("com.x").unwrap().file, "x.clap");
        assert!(read.entry_for_file("y.clap").is_none());
    }

    #[test]
    fn a_corrupt_manifest_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join(MANIFEST_FILE), b"{").unwrap();
        assert!(Manifest::read(dir.path()).is_err());
    }
}
```

Create `crates/adapters/plugins/src/scanner.rs` with only its test module:

```rust
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_report_parses() {
        let json = br#"{"schema":1,"plugins":[{"id":"a","name":"A","vendor":"","version":"1",
            "description":null,"features":["audio-effect"]}]}"#;
        let plugins = parse_report(json).unwrap();
        assert_eq!(plugins[0].id, "a");
        assert_eq!(plugins[0].features, vec!["audio-effect".to_owned()]);
    }

    #[test]
    fn garbage_and_other_schemas_are_errors() {
        assert!(parse_report(b"nope").is_err());
        let other = br#"{"schema":2,"plugins":[]}"#;
        assert!(parse_report(other).unwrap_err().0.contains("schema 2"));
    }
}
```

- [ ] **Step 2: Run to verify failure**

Run: `cargo test -p infamous-adapter-plugins`
Expected: FAIL to compile: the `pub use` lines in `lib.rs` name types that do not exist yet, and
the three test modules call `PluginDirs::for_os`, `hash_bundle`, `Manifest::read` and
`parse_report`, none of which exist.

- [ ] **Step 3: Implement**

`layout.rs`, above the tests:

```rust
//! Where plugins and the catalog's state live on each platform (spec section 6).

use std::path::{Path, PathBuf};

/// The folders and files the catalog uses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginDirs {
    /// Installed plugins (app-managed folder).
    pub managed: PathBuf,
    /// The catalog's persistent state (enabled plugins, crash list).
    pub state_file: PathBuf,
    /// Folders other software installs CLAP plugins into (read-only, third party).
    pub third_party: Vec<PathBuf>,
}

fn absolute(path: Option<&Path>) -> Option<&Path> {
    path.filter(|p| p.is_absolute())
}

impl PluginDirs {
    /// The locations for `os` (`"linux"` or `"macos"`, as in `std::env::consts::OS`).
    ///
    /// `xdg_data_home` and `xdg_config_home` are the values of those environment variables; they
    /// count only when absolute, as the XDG Base Directory specification says.
    pub fn for_os(
        os: &str,
        home: &Path,
        xdg_data_home: Option<&Path>,
        xdg_config_home: Option<&Path>,
    ) -> Self {
        if os == "macos" {
            let support = home.join("Library/Application Support/infamous-audio");
            return Self {
                managed: support.join("plugins"),
                state_file: support.join("plugins-state.json"),
                third_party: vec![
                    home.join("Library/Audio/Plug-Ins/CLAP"),
                    PathBuf::from("/Library/Audio/Plug-Ins/CLAP"),
                ],
            };
        }
        let data = absolute(xdg_data_home)
            .map_or_else(|| home.join(".local/share"), Path::to_path_buf)
            .join("infamous-audio");
        let config = absolute(xdg_config_home)
            .map_or_else(|| home.join(".config"), Path::to_path_buf)
            .join("infamous-audio");
        Self {
            managed: data.join("plugins"),
            state_file: config.join("plugins-state.json"),
            third_party: vec![
                home.join(".clap"),
                PathBuf::from("/usr/lib/clap"),
                PathBuf::from("/usr/local/lib/clap"),
            ],
        }
    }
}
```

`manifest.rs`, above the tests:

```rust
//! The manifest of first-party plugins: file name, SHA-256 and identity of each bundle.
//!
//! `cargo xtask bundle` writes it next to the bundles. The catalog installs and loads a
//! first-party plugin only when the file still has the recorded hash. (Signing the manifest is
//! part of plugin distribution, sub-project 10.)

use std::fs;
use std::io;
use std::path::Path;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// Name of the manifest file inside a plugin folder.
pub const MANIFEST_FILE: &str = "manifest.json";

/// One bundle in the manifest.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ManifestEntry {
    /// File (or macOS bundle directory) name, for example `infamous-compressor.clap`.
    pub file: String,
    /// Lower-case hex SHA-256 of the bundle (see [`hash_bundle`]).
    pub sha256: String,
    /// CLAP id of the plugin in the bundle.
    pub id: String,
    /// Plugin version.
    pub version: String,
}

/// The manifest of a plugin folder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Manifest {
    /// Format version.
    pub schema: u32,
    /// The bundles.
    pub plugins: Vec<ManifestEntry>,
}

impl Manifest {
    /// The current format.
    pub const SCHEMA: u32 = 1;

    /// Reads `dir/manifest.json`; `None` when there is none.
    pub fn read(dir: &Path) -> io::Result<Option<Self>> {
        match fs::read(dir.join(MANIFEST_FILE)) {
            Ok(bytes) => serde_json::from_slice(&bytes)
                .map(Some)
                .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e),
        }
    }

    /// The entry for the bundle called `file`.
    pub fn entry_for_file(&self, file: &str) -> Option<&ManifestEntry> {
        self.plugins.iter().find(|e| e.file == file)
    }

    /// The entry for the plugin `id`.
    pub fn entry_for_id(&self, id: &str) -> Option<&ManifestEntry> {
        self.plugins.iter().find(|e| e.id == id)
    }
}

/// SHA-256 of a bundle as lower-case hex. A file hashes its bytes; a directory (macOS bundle)
/// hashes every file in sorted path order, each preceded by its relative path, so renaming or
/// editing anything inside changes the result.
pub fn hash_bundle(path: &Path) -> io::Result<String> {
    let mut hasher = Sha256::new();
    if path.is_dir() {
        hash_directory(path, path, &mut hasher)?;
    } else {
        hasher.update(fs::read(path)?);
    }
    Ok(hasher
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect())
}

fn hash_directory(root: &Path, dir: &Path, hasher: &mut Sha256) -> io::Result<()> {
    let mut entries: Vec<_> = fs::read_dir(dir)?.collect::<Result<_, _>>()?;
    entries.sort_by_key(fs::DirEntry::file_name);
    for entry in entries {
        let path = entry.path();
        if path.is_dir() {
            hash_directory(root, &path, hasher)?;
        } else {
            let relative = path.strip_prefix(root).unwrap_or(&path);
            hasher.update(relative.to_string_lossy().as_bytes());
            hasher.update(fs::read(&path)?);
        }
    }
    Ok(())
}
```

`scanner.rs`, above the tests:

```rust
//! Reading the descriptors of a bundle, behind a trait so the catalog can be tested without
//! loading real plugins.

use std::path::Path;

use serde::{Deserialize, Serialize};

/// What a bundle says about one of its plugins (the JSON the scan helper prints).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScannedPlugin {
    /// CLAP id.
    pub id: String,
    /// Display name.
    pub name: String,
    /// Vendor; empty when unknown.
    pub vendor: String,
    /// Version; empty when unknown.
    pub version: String,
    /// One-line description.
    pub description: Option<String>,
    /// CLAP feature tags.
    pub features: Vec<String>,
}

/// The scan helper's output for one bundle.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScanReport {
    /// Format version; this adapter understands [`ScanReport::SCHEMA`].
    pub schema: u32,
    /// The plugins of the bundle.
    pub plugins: Vec<ScannedPlugin>,
}

impl ScanReport {
    /// The report format this adapter reads.
    pub const SCHEMA: u32 = 1;
}

/// Why a bundle could not be scanned.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct ScanError(pub String);

/// Reads the plugin descriptors of a bundle.
pub trait BundleScanner: Send + Sync {
    /// The plugins in `bundle`, or why they cannot be read.
    fn scan(&self, bundle: &Path) -> Result<Vec<ScannedPlugin>, ScanError>;
}

/// Parses the helper's JSON output.
pub fn parse_report(json: &[u8]) -> Result<Vec<ScannedPlugin>, ScanError> {
    let report: ScanReport = serde_json::from_slice(json)
        .map_err(|e| ScanError(format!("unreadable scan report: {e}")))?;
    if report.schema != ScanReport::SCHEMA {
        return Err(ScanError(format!(
            "scan report schema {} is not understood (expected {})",
            report.schema,
            ScanReport::SCHEMA
        )));
    }
    Ok(report.plugins)
}
```

- [ ] **Step 4: Run to verify they pass**

Run: `cargo test -p infamous-adapter-plugins`
Expected: PASS — 9 unit tests (3 layout, 4 manifest, 2 scanner).

- [ ] **Step 5: Lint and commit**

Run: `cargo clippy --workspace --all-targets --all-features -- -D warnings`, then
`cargo fmt --all --check`, `cargo xtask arch-check`, `cargo deny check` and `mise run rs-check`.
Expected: clean. `sha2` is a new dependency pinned at `"0.10"` (MIT/Apache-2.0) by
`shared-constraints.md`, so `cargo deny check` is part of the gate; the adapter's only workspace
dependencies are `infamous-application` and `infamous-domain`, which the `Adapter` layer allows.

```bash
git add Cargo.toml Cargo.lock crates/adapters/plugins
git commit -m "feat(plugins): add plugin folders, the manifest and the bundle scan trait"
```

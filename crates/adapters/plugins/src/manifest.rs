//! The manifest of first-party plugins: file name, SHA-256 and identity of each bundle.
//!
//! `cargo xtask package-plugins` writes it next to the bundles. The catalog installs and loads
//! a first-party plugin only when the file still has the recorded hash. (Signing the manifest is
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
    ///
    /// A manifest whose `schema` is not [`Self::SCHEMA`] is an error, never a document to
    /// read under schema-1 semantics: a newer format could describe the folder differently
    /// (different verification fields, different trust assumptions), so it fails closed —
    /// the callers treat an unreadable manifest as "no manifest" and refuse the bundles.
    /// The same rule the scan-report parser applies to foreign report schemas (L-1).
    pub fn read(dir: &Path) -> io::Result<Option<Self>> {
        match fs::read(dir.join(MANIFEST_FILE)) {
            Ok(bytes) => {
                let manifest: Self = serde_json::from_slice(&bytes)
                    .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
                if manifest.schema != Self::SCHEMA {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        format!(
                            "manifest schema {} is not understood (expected {})",
                            manifest.schema,
                            Self::SCHEMA
                        ),
                    ));
                }
                Ok(Some(manifest))
            }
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

    /// A manifest from a format this build does not understand must be rejected, not read
    /// under schema-1 semantics — the same rule `parse_report` applies to scan reports
    /// (final review L-1).
    #[test]
    fn a_manifest_from_a_foreign_schema_is_rejected() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(
            dir.path().join(MANIFEST_FILE),
            br#"{"schema": 2, "plugins": [{"file": "x.clap", "sha256": "00", "id": "com.x", "version": "1"}]}"#,
        )
        .unwrap();
        let error = Manifest::read(dir.path()).unwrap_err();
        assert!(
            error.to_string().contains("schema 2"),
            "the error must name the rejected schema: {error}"
        );
    }
}

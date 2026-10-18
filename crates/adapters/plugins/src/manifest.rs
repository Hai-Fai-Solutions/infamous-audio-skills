//! The manifest of first-party plugins: file name, SHA-256 and identity of each bundle.
//!
//! `cargo xtask package-plugins` writes it next to the bundles. The catalog installs and loads
//! a first-party plugin only when the file still has the recorded hash. (Signing the manifest is
//! part of plugin distribution, sub-project 10.)
//!
//! # What the hash does and does not defend against
//!
//! * **Corruption and accidents**, yes: a first-party bundle that changed since packaging is refused
//!   (`verify` at scan time, `verify_at_load` right before the loader gets the path).
//! * **An attacker who can write the plugin folder**, no: the manifest lives in the same
//!   user-writable folder as the bundle, so whoever can replace the bundle can replace the hash.
//!   Signing the manifest is part of distribution (sub-project 10); until then the manifest is
//!   *unsigned* and the architecture overview's "signed manifest" is a target, not a fact.
//! * **Time of check to time of use**: `verify_at_load` re-hashes immediately before returning
//!   the path, but the host `dlopen`s it afterwards. A writer who wins that race is the same
//!   attacker as above. Closing the window would mean loading from a private copy or a file
//!   descriptor; it is not planned.
//! * **Symlinks** inside a bundle are hashed as links and copied as links; they are never followed,
//!   and a tree deeper than [`MAX_BUNDLE_DEPTH`] is an error.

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

/// How deep a bundle's directory tree may nest. Real bundles are three or four levels deep; the cap
/// turns a pathological tree into an error instead of an endless walk.
pub(crate) const MAX_BUNDLE_DEPTH: usize = 32;

/// SHA-256 of a bundle as lower-case hex. A file hashes its bytes; a directory (macOS bundle)
/// hashes every file in sorted path order, each preceded by its relative path, so renaming or
/// editing anything inside changes the result.
pub fn hash_bundle(path: &Path) -> io::Result<String> {
    let mut hasher = Sha256::new();
    if path.is_dir() {
        hash_directory(path, path, 0, &mut hasher)?;
    } else {
        hasher.update(fs::read(path)?);
    }
    Ok(hasher
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect())
}

fn hash_directory(root: &Path, dir: &Path, depth: usize, hasher: &mut Sha256) -> io::Result<()> {
    if depth > MAX_BUNDLE_DEPTH {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "{} is nested more than {MAX_BUNDLE_DEPTH} levels deep",
                dir.display()
            ),
        ));
    }
    let mut entries: Vec<_> = fs::read_dir(dir)?.collect::<Result<_, _>>()?;
    entries.sort_by_key(fs::DirEntry::file_name);
    for entry in entries {
        let path = entry.path();
        // `file_type` does not follow links: a symlink is a link, never the thing it points at.
        let kind = entry.file_type()?;
        let relative = path.strip_prefix(root).unwrap_or(&path);
        if kind.is_symlink() {
            hasher.update(b"symlink:");
            hasher.update(relative.to_string_lossy().as_bytes());
            hasher.update(b"->");
            hasher.update(fs::read_link(&path)?.to_string_lossy().as_bytes());
        } else if kind.is_dir() {
            hash_directory(root, &path, depth + 1, hasher)?;
        } else {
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

    /// Compatibility pin: a tree without symlinks hashes exactly as it did before this task
    /// (sorted by file name; each file contributes its relative path, then its bytes), so the
    /// manifests already written stay valid.
    #[test]
    fn regular_trees_hash_exactly_as_before() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("a"), b"1").unwrap();
        fs::create_dir(dir.path().join("sub")).unwrap();
        fs::write(dir.path().join("sub/b"), b"2").unwrap();
        let mut expected = Sha256::new();
        expected.update(b"a");
        expected.update(b"1");
        expected.update(b"sub/b");
        expected.update(b"2");
        let expected: String = expected
            .finalize()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        assert_eq!(hash_bundle(dir.path()).unwrap(), expected);
    }

    /// Review finding M6: one link back to the bundle used to fail after 40 levels with ELOOP.
    #[cfg(unix)]
    #[test]
    fn a_symlink_to_the_bundle_itself_is_hashed_not_followed() {
        let dir = tempfile::tempdir().unwrap();
        let bundle = dir.path().join("p.clap");
        fs::create_dir(&bundle).unwrap();
        fs::write(bundle.join("lib"), b"code").unwrap();
        std::os::unix::fs::symlink(".", bundle.join("loop")).unwrap();
        let first = hash_bundle(&bundle).expect("a link must not make the bundle unreadable");
        // Retargeting the link changes the hash; the link is part of the bundle.
        fs::remove_file(bundle.join("loop")).unwrap();
        std::os::unix::fs::symlink("lib", bundle.join("loop")).unwrap();
        assert_ne!(hash_bundle(&bundle).unwrap(), first);
    }

    /// Several links back to the bundle: the walk must stay linear in the bundle's real size.
    #[cfg(unix)]
    #[test]
    fn several_cyclic_links_do_not_explode_the_walk() {
        let dir = tempfile::tempdir().unwrap();
        let bundle = dir.path().join("p.clap");
        fs::create_dir(&bundle).unwrap();
        for name in ["a", "b", "c"] {
            std::os::unix::fs::symlink(".", bundle.join(name)).unwrap();
        }
        assert!(hash_bundle(&bundle).is_ok());
    }

    /// What a link points at outside the bundle is not part of the hash.
    #[cfg(unix)]
    #[test]
    fn what_a_link_points_at_outside_the_bundle_is_not_read() {
        let dir = tempfile::tempdir().unwrap();
        let outside = dir.path().join("outside.txt");
        fs::write(&outside, b"secret one").unwrap();
        let bundle = dir.path().join("p.clap");
        fs::create_dir(&bundle).unwrap();
        std::os::unix::fs::symlink(&outside, bundle.join("x")).unwrap();
        let before = hash_bundle(&bundle).unwrap();
        fs::write(&outside, b"secret two").unwrap();
        assert_eq!(hash_bundle(&bundle).unwrap(), before);
    }

    #[test]
    fn an_absurdly_deep_tree_is_an_error_not_a_long_walk() {
        let dir = tempfile::tempdir().unwrap();
        let mut deep = dir.path().to_path_buf();
        for _ in 0..(MAX_BUNDLE_DEPTH + 8) {
            deep.push("d");
        }
        fs::create_dir_all(&deep).unwrap();
        let error = hash_bundle(dir.path()).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidData, "{error}");
    }
}

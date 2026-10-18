//! Loading CLAP bundles and reading their plugin descriptors.
//!
//! This is the only module of the crate that is allowed to use `unsafe` code: loading a shared
//! library runs its initialisers, which no safe API can vouch for.

#![allow(unsafe_code)]

use std::path::{Path, PathBuf};

use clack_host::prelude::PluginEntry;
use serde::{Deserialize, Serialize};

/// Why a bundle could not be loaded or read.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ClapError {
    /// The file is not a loadable CLAP bundle.
    #[error("cannot load {path}: {message}")]
    Load {
        /// The bundle.
        path: PathBuf,
        /// What went wrong.
        message: String,
    },
    /// The bundle loads but exposes no plugin factory.
    #[error("{0} has no plugin factory")]
    NoFactory(PathBuf),
}

/// What a bundle says about one of its plugins.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScannedPlugin {
    /// CLAP id, for example `com.hai-fai.infamous.compressor`.
    pub id: String,
    /// Display name.
    pub name: String,
    /// Vendor name; empty when the plugin gives none.
    pub vendor: String,
    /// Version string; empty when the plugin gives none.
    pub version: String,
    /// One-line description, if any.
    pub description: Option<String>,
    /// CLAP feature tags such as `audio-effect`.
    pub features: Vec<String>,
}

/// The output of the scan helper: one JSON object per bundle. Written by the helper; the plugins adapter reads it.
/// The two crates keep their own copies because adapters may not depend on each other; `contracts/scan-report-v1.json`
/// is the shared reference both test against.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScanReport {
    /// Version of this format; bump when fields change meaning.
    pub schema: u32,
    /// The plugins of the bundle.
    pub plugins: Vec<ScannedPlugin>,
}

impl ScanReport {
    /// The current report format.
    pub const SCHEMA: u32 = 1;
}

/// Loads the bundle at `path`.
pub(crate) fn load_entry(path: &Path) -> Result<PluginEntry, ClapError> {
    // SAFETY: loading a CLAP bundle executes code from that file. The caller only passes paths
    // the plugin catalog resolved (first-party files verified by hash, or third-party files the
    // user enabled), and `scan_bundle` runs in a helper process for untrusted files.
    unsafe { PluginEntry::load(path) }.map_err(|e| ClapError::Load {
        path: path.to_path_buf(),
        message: e.to_string(),
    })
}

fn text(value: Option<&std::ffi::CStr>) -> String {
    value.map_or_else(String::new, |s| s.to_string_lossy().into_owned())
}

/// Reads the descriptors of every plugin in the bundle without creating an instance.
pub fn scan_bundle(path: &Path) -> Result<ScanReport, ClapError> {
    let entry = load_entry(path)?;
    let factory = entry
        .get_plugin_factory()
        .ok_or_else(|| ClapError::NoFactory(path.to_path_buf()))?;
    let plugins = factory
        .plugin_descriptors()
        .filter_map(|d| {
            let id = d.id()?.to_string_lossy().into_owned();
            Some(ScannedPlugin {
                name: d
                    .name()
                    .map_or_else(|| id.clone(), |n| n.to_string_lossy().into_owned()),
                id,
                vendor: text(d.vendor()),
                version: text(d.version()),
                description: d.description().map(|s| s.to_string_lossy().into_owned()),
                features: d
                    .features()
                    .map(|f| f.to_string_lossy().into_owned())
                    .collect(),
            })
        })
        .collect();
    Ok(ScanReport {
        schema: ScanReport::SCHEMA,
        plugins,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_file_is_a_load_error() {
        let error = scan_bundle(Path::new("/nonexistent/none.clap")).unwrap_err();
        assert!(matches!(error, ClapError::Load { .. }), "{error}");
    }

    #[test]
    fn a_file_that_is_not_a_library_is_a_load_error() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("fake.clap");
        std::fs::write(&path, b"this is not a shared library").unwrap();
        assert!(matches!(scan_bundle(&path), Err(ClapError::Load { .. })));
    }

    #[test]
    fn the_report_round_trips_through_json() {
        let report = ScanReport {
            schema: ScanReport::SCHEMA,
            plugins: vec![ScannedPlugin {
                id: "a.b".into(),
                name: "B".into(),
                vendor: String::new(),
                version: "1".into(),
                description: None,
                features: vec!["audio-effect".into()],
            }],
        };
        let json = serde_json::to_string(&report).unwrap();
        assert_eq!(serde_json::from_str::<ScanReport>(&json).unwrap(), report);
    }
}

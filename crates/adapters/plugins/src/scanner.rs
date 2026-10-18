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

/// The scan helper's output for one bundle. Written by the helper; this adapter reads it.
/// The two crates keep their own copies because adapters may not depend on each other; `contracts/scan-report-v1.json`
/// is the shared reference both test against.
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

    const CONTRACT: &str = include_str!("../../../../contracts/scan-report-v1.json");

    /// The reading side of the shared contract (`contracts/scan-report-v1.json`); the engine crate
    /// tests the writing side against the same file.
    #[test]
    fn the_scan_report_matches_the_shared_contract() {
        let plugins = parse_report(CONTRACT.as_bytes()).unwrap();
        assert_eq!(plugins.len(), 2);
        assert_eq!(plugins[0].id, "com.example.full");
        assert_eq!(
            plugins[0].description.as_deref(),
            Some("A plugin with everything filled in")
        );
        assert_eq!(
            plugins[0].features,
            vec!["audio-effect".to_owned(), "stereo".to_owned()]
        );
        assert_eq!(plugins[1].description, None);
        assert!(plugins[1].features.is_empty());

        let report = ScanReport {
            schema: ScanReport::SCHEMA,
            plugins,
        };
        let written = serde_json::to_value(&report).unwrap();
        let contract: serde_json::Value = serde_json::from_str(CONTRACT).unwrap();
        assert_eq!(written, contract);
    }
}

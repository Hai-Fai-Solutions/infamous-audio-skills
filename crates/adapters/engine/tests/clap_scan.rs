//! Reading the descriptors of the real plugins, in process and through the helper binary.

#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

mod support;

use std::process::Command;

use infamous_adapter_engine::{ScanReport, ScannedPlugin, scan_bundle};

const CONTRACT: &str = include_str!("../../../../contracts/scan-report-v1.json");

fn expected_report() -> ScanReport {
    ScanReport {
        schema: ScanReport::SCHEMA,
        plugins: vec![
            ScannedPlugin {
                id: "com.example.full".into(),
                name: "Full".into(),
                vendor: "Example Audio".into(),
                version: "1.2.3".into(),
                description: Some("A plugin with everything filled in".into()),
                features: vec!["audio-effect".into(), "stereo".into()],
            },
            ScannedPlugin {
                id: "com.example.minimal".into(),
                name: "Minimal".into(),
                vendor: String::new(),
                version: String::new(),
                description: None,
                features: Vec::new(),
            },
        ],
    }
}

/// Review finding M14: the helper's output is the wire format the plugins crate parses. Both sides
/// are tested against `contracts/scan-report-v1.json`; this is the writing side.
#[test]
fn the_scan_report_matches_the_shared_contract() {
    let parsed: ScanReport = serde_json::from_str(CONTRACT).unwrap();
    assert_eq!(parsed, expected_report());
    let written = serde_json::to_value(expected_report()).unwrap();
    let contract: serde_json::Value = serde_json::from_str(CONTRACT).unwrap();
    assert_eq!(
        written, contract,
        "the helper no longer writes the documented format"
    );
}

#[test]
fn the_compressor_describes_itself() {
    let report = scan_bundle(&support::compressor()).unwrap();
    assert_eq!(report.schema, ScanReport::SCHEMA);
    let [plugin] = report.plugins.as_slice() else {
        panic!("expected one plugin, got {:?}", report.plugins);
    };
    assert_eq!(plugin.id, "com.hai-fai.infamous.compressor");
    assert_eq!(plugin.name, "Infamous Compressor");
    assert_eq!(plugin.vendor, "Hai-Fai Solutions");
    assert!(plugin.features.iter().any(|f| f == "audio-effect"));
    assert!(plugin.features.iter().any(|f| f == "compressor"));
}

#[test]
fn the_helper_binary_prints_the_report_as_json() {
    let output = Command::new(env!("CARGO_BIN_EXE_infamous-plugin-scan"))
        .arg(support::fixture())
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let report: ScanReport = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report.plugins[0].id, "com.hai-fai.infamous.test-fixture");
}

#[test]
fn the_helper_binary_fails_cleanly_on_a_bad_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("broken.clap");
    std::fs::write(&path, b"not a library").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_infamous-plugin-scan"))
        .arg(&path)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&output.stderr).contains("cannot load"));
}

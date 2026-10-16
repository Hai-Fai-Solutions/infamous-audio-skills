//! Reading the descriptors of the real plugins, in process and through the helper binary.

#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

mod support;

use std::process::Command;

use infamous_adapter_engine::{ScanReport, scan_bundle};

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

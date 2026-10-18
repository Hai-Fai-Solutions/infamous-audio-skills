//! The compressor against reference output captured from infamous-audio v0.11.0
//! (`tests/golden/capture_compressor_v0_11_0.sh`).

#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

use std::path::PathBuf;

use infamous_dsp::{Compressor, CompressorSettings};
use infamous_units::{Db, Milliseconds, SampleRate};
use sha2::{Digest, Sha256};

fn golden_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/golden")
}

fn golden(name: &str) -> Vec<f32> {
    let path = golden_dir().join(format!("{name}.f32"));
    let bytes =
        std::fs::read(&path).unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()));
    let (chunks, _) = bytes.as_chunks::<4>();
    chunks.iter().map(|b| f32::from_le_bytes(*b)).collect()
}

fn check(name: &str, rate: u32, settings: CompressorSettings) {
    let mut samples = golden("input");
    Compressor::new(SampleRate(rate), settings).process_mono(&mut samples);
    let expected = golden(name);
    assert_eq!(samples.len(), expected.len());
    let worst = samples
        .iter()
        .zip(&expected)
        .map(|(a, b)| (a - b).abs())
        .fold(0.0_f32, f32::max);
    assert!(worst < 1e-5, "{name}: worst difference {worst}");
}

#[test]
fn drums_preset_matches_v0_11_0() {
    check(
        "drums",
        48_000,
        CompressorSettings {
            threshold: Db(-20.0),
            ratio: 4.0,
            attack: Milliseconds(5.0),
            release: Milliseconds(100.0),
            makeup: Db(6.0),
            wet_pct: 100.0,
        },
    );
}

#[test]
fn bass_preset_at_44k_matches_v0_11_0() {
    check(
        "bass_44k",
        44_100,
        CompressorSettings {
            threshold: Db(-24.0),
            ratio: 3.0,
            attack: Milliseconds(30.0),
            release: Milliseconds(150.0),
            makeup: Db(4.0),
            wet_pct: 100.0,
        },
    );
}

#[test]
fn a_fast_blended_setting_matches_v0_11_0() {
    check(
        "blend",
        48_000,
        CompressorSettings {
            threshold: Db(-18.0),
            ratio: 8.0,
            attack: Milliseconds(0.1),
            release: Milliseconds(10.0),
            makeup: Db(0.0),
            wet_pct: 50.0,
        },
    );
}

#[test]
fn the_reference_actually_compresses() {
    // Guards against a golden file that is just the input.
    let input = golden("input");
    let drums = golden("drums");
    let differs = input.iter().zip(&drums).any(|(a, b)| (a - b).abs() > 0.05);
    assert!(differs);
}

/// Reads `tests/golden/checksums.sha256`: the commit the fixtures were captured from and the
/// SHA-256 of every fixture, both written by `capture_compressor_v0_11_0.sh`.
fn recorded_provenance() -> (String, Vec<(String, String)>) {
    let path = golden_dir().join("checksums.sha256");
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()));
    let mut commit = String::new();
    let mut checksums = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some(rest) = line.strip_prefix("commit ") {
            commit = rest.trim().to_owned();
            continue;
        }
        if let Some(rest) = line.strip_prefix("tag ") {
            assert_eq!(rest.trim(), "v0.11.0", "checksums.sha256: unexpected tag");
            continue;
        }
        let (hash, name) = line
            .split_once("  ")
            .unwrap_or_else(|| panic!("checksums.sha256: malformed line: {line}"));
        assert_eq!(hash.len(), 64, "checksums.sha256: not a SHA-256: {line}");
        checksums.push((name.to_owned(), hash.to_owned()));
    }
    assert!(!commit.is_empty(), "checksums.sha256 records no commit");
    assert!(
        !checksums.is_empty(),
        "checksums.sha256 records no fixtures"
    );
    (commit, checksums)
}

#[test]
fn every_golden_fixture_matches_its_recorded_sha256() {
    // Binds the committed fixtures to the v0.11.0 capture: if a fixture is regenerated from the
    // port or hand-edited, this fails instead of letting every golden test pass forever.
    let (_, checksums) = recorded_provenance();
    for (name, expected) in &checksums {
        let path = golden_dir().join(name);
        let bytes =
            std::fs::read(&path).unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()));
        let actual: String = Sha256::digest(&bytes)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        assert_eq!(
            actual, *expected,
            "{name}: fixture does not match its recorded SHA-256; it was regenerated from \
             something other than the capture script or hand-edited. Only \
             capture_compressor_v0_11_0.sh may rewrite fixtures and checksums.sha256."
        );
    }
    // Conversely, a fixture added without a recorded hash must not slip through unpinned.
    let pinned: Vec<&str> = checksums.iter().map(|(name, _)| name.as_str()).collect();
    for entry in std::fs::read_dir(golden_dir()).expect("read golden dir") {
        let name = entry.expect("read dir entry").file_name();
        let name = name.to_string_lossy();
        if name.ends_with(".f32") {
            assert!(
                pinned.contains(&name.as_ref()),
                "{name} exists but is not pinned in checksums.sha256; re-run the capture script"
            );
        }
    }
}

/// Appended to the provenance failures that a shallow checkout trips. The tag and the commit it
/// names live in history a `--depth 1` clone does not have, so CI must fetch them.
const SHALLOW_HINT: &str = "if this is a shallow checkout (git clone --depth 1 / actions/checkout \
                            with fetch-depth: 1, which has neither tags nor history), that is \
                            why: this test needs the v0.11.0 tag and the commit behind the \
                            fixtures, so the CI job must fetch with fetch-depth: 0";

#[test]
fn the_recorded_v0_11_0_commit_still_resolves() {
    // The pin is only worth something if the commit it names still exists and the tag still
    // points at it. Needs git; the workspace is always developed from a checkout.
    let (commit, _) = recorded_provenance();
    let dir = env!("CARGO_MANIFEST_DIR");
    let exists = std::process::Command::new("git")
        .current_dir(dir)
        .args(["cat-file", "-e", &format!("{commit}^{{commit}}")])
        .output()
        .unwrap_or_else(|e| panic!("running git failed: {e}"));
    assert!(
        exists.status.success(),
        "recorded commit {commit} no longer exists in this repository; {SHALLOW_HINT}"
    );
    let tag = std::process::Command::new("git")
        .current_dir(dir)
        .args(["rev-parse", "--verify", "--quiet", "v0.11.0^{commit}"])
        .output()
        .unwrap_or_else(|e| panic!("running git failed: {e}"));
    assert!(
        tag.status.success(),
        "tag v0.11.0 no longer resolves; the fixtures' provenance cannot be verified; \
         {SHALLOW_HINT}"
    );
    let tag_sha = String::from_utf8_lossy(&tag.stdout).trim().to_owned();
    assert_eq!(
        tag_sha, commit,
        "tag v0.11.0 now points at {tag_sha} but the fixtures were captured from {commit}"
    );
}

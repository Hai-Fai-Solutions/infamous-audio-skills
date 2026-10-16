//! The compressor against reference output captured from infamous-audio v0.11.0
//! (`tests/golden/capture_compressor_v0_11_0.sh`).

#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

use std::path::PathBuf;

use infamous_dsp::{Compressor, CompressorSettings};
use infamous_units::{Db, Milliseconds, SampleRate};

fn golden(name: &str) -> Vec<f32> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/golden")
        .join(format!("{name}.f32"));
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

#!/bin/sh
# Captures reference outputs of the v0.11.0 compressor (rust/audiofx, the algorithm of record).
#
# Run from the repository root:  sh crates/dsp/tests/golden/capture_compressor_v0_11_0.sh
# Needs: git, cargo, sha256sum. The tag is exported with `git archive`, so the working tree is untouched.
# Writes input.f32 and one <case>.f32 per case (raw little-endian f32, mono) next to this script,
# and rewrites checksums.sha256 — the tag-commit and SHA-256 pins that tests/golden_compressor.rs
# verifies. Never regenerate the .f32 files without letting it rewrite checksums.sha256 too;
# the two must not drift, and a fixture that no longer matches its recorded hash fails the golden tests.
set -eu

OUT="$(cd "$(dirname "$0")" && pwd)"
WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT

git rev-parse --verify --quiet v0.11.0 >/dev/null || { echo "tag v0.11.0 not found" >&2; exit 1; }
git archive v0.11.0 rust/audiofx | tar -x -C "$WORK"
mkdir -p "$WORK/rust/audiofx/examples"

cat > "$WORK/rust/audiofx/examples/capture.rs" <<'RS'
use audiofx::compressor::compress;
use audiofx::{CompressorModel, CompressorParams};
use std::io::Write;

const SAMPLES: usize = 24_000;

/// Quiet part, loud tone with noise, decaying tail: exercises attack, release and the knee.
fn input() -> Vec<f32> {
    let mut state: u32 = 12_345;
    (0..SAMPLES)
        .map(|n| {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let noise = ((state >> 8) as f32 / 8_388_608.0 - 1.0) * 0.05;
            let tone = (2.0 * std::f32::consts::PI * 220.0 * n as f32 / 48_000.0).sin();
            let level = match n {
                0..=4_799 => 0.02,
                4_800..=14_399 => 0.8,
                _ => 0.8 * (1.0 - (n - 14_400) as f32 / 9_600.0),
            };
            level * tone + noise
        })
        .collect()
}

fn write(path: &str, samples: &[f32]) {
    let mut file = std::fs::File::create(path).expect("create");
    for s in samples {
        file.write_all(&s.to_le_bytes()).expect("write");
    }
}

fn main() {
    let out = std::env::args().nth(1).expect("output directory");
    let signal = input();
    write(&format!("{out}/input.f32"), &signal);
    let cases: [(&str, u32, f32, f32, f32, f32, f32, f32); 3] = [
        // name, rate, threshold_db, ratio, attack_ms, release_ms, makeup_db, wet_pct
        ("drums", 48_000, -20.0, 4.0, 5.0, 100.0, 6.0, 100.0),
        ("bass_44k", 44_100, -24.0, 3.0, 30.0, 150.0, 4.0, 100.0),
        ("blend", 48_000, -18.0, 8.0, 0.1, 10.0, 0.0, 50.0),
    ];
    for (name, rate, threshold_db, ratio, attack_ms, release_ms, makeup_db, wet_pct) in cases {
        let params = CompressorParams {
            model: CompressorModel::Vca,
            threshold_db,
            ratio,
            attack_ms,
            release_ms,
            makeup_db,
            wet_pct,
        };
        write(&format!("{out}/{name}.f32"), &compress(&signal, &params, rate));
    }
}
RS

(cd "$WORK/rust/audiofx" && cargo run --quiet --release --example capture -- "$OUT")
ls -l "$OUT"/*.f32

# Regenerate the provenance pins so the fixtures and checksums.sha256 cannot drift apart.
{
    printf '%s\n' \
        '# SHA-256 pins for the v0.11.0 golden fixtures in this directory.' \
        '# Written by capture_compressor_v0_11_0.sh, which captures the fixtures from the tag' \
        '# below and pins them here; verified by tests/golden_compressor.rs. Never regenerate' \
        '# a fixture without letting the capture script rewrite this file alongside it.' \
        'tag v0.11.0' \
        "commit $(git rev-parse v0.11.0^{commit})"
    (cd "$OUT" && sha256sum input.f32 drums.f32 bass_44k.f32 blend.f32)
} > "$OUT/checksums.sha256"
echo "wrote $OUT/checksums.sha256"

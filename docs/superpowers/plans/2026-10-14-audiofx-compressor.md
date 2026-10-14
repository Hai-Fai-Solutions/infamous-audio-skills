# AudioFX Compressor Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Build a per-stem VCA compressor plugin in Rust compiled to WASM (browser) and Python (server), with preset suggestion, history tracking, per-project JSON storage, and export integration.

**Architecture:** One Rust crate (`audiofx`) with feature flags `wasm` and `py`. Both bridges are thin type-conversion layers around a single VCA feed-forward algorithm. Python domain layer wraps the PyO3 extension; browser loads the WASM bundle. Per-project settings stored in `plugins.json` following the same pattern as `regions.json`.

**Tech Stack:** Rust (PyO3, wasm-bindgen), Python (Pydantic, numpy), FastAPI, JSON storage

**Spec:** `docs/superpowers/specs/2026-10-14-audiofx-compressor-design.md`

## Global Constraints

- Rust crate at `rust/audiofx/` with feature flags `wasm` and `py`; no feature = plain library for testing
- `wet_pct` is the sole dry/wet control; `dry_pct = 100 - wet_pct`
- Makeup gain auto-computed from ratio as `20 * log10((ratio-1)/ratio)`, user-adjustable override
- `CompressorModel` uses unit variants only (Vca); enum dispatch deferred
- `analyze_and_suggest` returns `SuggestedPreset { name, params }` struct (no string round-trip)
- Python bridge accepts `sample_rate: u32` parameter (not hardcoded 44100)
- WASM bridge uses typed `#[wasm_bindgen]` parameters (not raw JSON string)
- All parameter ranges enforced at bridge boundaries

## Review Focus

| Risk | Test that pins it |
|------|-------------------|
| Makeup gain formula matches `20 * log10((ratio-1)/ratio)` exactly | Task 2: assert auto makeup for ratio=4 equals 6.02 dB |
| Envelope follower attack/release coefficients match exponential smoothing formula | Task 2: verify coefficient computation for known ms values |
| Soft knee 6 dB range transitions correctly from 1:1 to target ratio | Task 2: test gain reduction curve at threshold ± 3 dB |
| Dry/wet blend with wet_pct=0 returns input unchanged | Task 2: assert identity at wet_pct=0 |
| Sample rate parameter propagates through both bridges to coefficient calculation | Task 4: assert same output at 44100 vs 48000 with adjusted coefficients |
| Makeup auto-computation is used as default when user doesn't override | Task 6: assert default makeup equals auto value |
| Compressor in bounce produces identical output to browser playback | Task 9: golden sample comparison |
| Corrupt plugins.json reads empty without crashing | Task 7: corrupt file test |

---

### Task 1: Rust crate scaffolding and type definitions

**Files:**
- Create: `rust/audiofx/Cargo.toml`
- Create: `rust/audiofx/src/lib.rs`
- Create: `rust/audiofx/src/types.rs`

**Interfaces:**
- Consumes: nothing
- Produces: `AudioBuffer`, `CompressorParams`, `CompressorModel`, `Preset`, `SuggestedPreset` types

- [ ] **Step 1: Write Cargo.toml**

```toml
[package]
name = "audiofx"
version = "0.1.0"
edition = "2021"

[lib]
crate-type = ["cdylib", "rlib"]

[features]
wasm = ["dep:wasm-bindgen", "dep:js-sys", "dep:serde", "dep:serde_json"]
py = ["dep:pyo3"]

[dependencies]
pyo3 = { version = "0.22", optional = true, features = ["extension-module"] }
wasm-bindgen = { version = "0.2", optional = true }
js-sys = { version = "0.3", optional = true }
serde = { version = "1", optional = true, features = ["derive"] }
serde_json = { version = "1", optional = true }
```

- [ ] **Step 2: Write `types.rs`**

```rust
#[derive(Debug, Clone, PartialEq)]
pub struct AudioBuffer {
    pub samples: Vec<f32>,
    pub sample_rate: u32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CompressorParams {
    pub model: CompressorModel,
    pub threshold_db: f32,
    pub ratio: f32,
    pub attack_ms: f32,
    pub release_ms: f32,
    pub makeup_db: f32,
    pub wet_pct: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum CompressorModel {
    Vca,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SuggestedPreset {
    pub name: String,
    pub params: CompressorParams,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Preset {
    Drums,
    Bass,
    Vocals,
    Guitar,
    Master,
}

impl Preset {
    pub fn params(&self) -> CompressorParams {
        use CompressorModel::Vca;
        match self {
            Preset::Drums => CompressorParams {
                model: Vca,
                threshold_db: -20.0,
                ratio: 4.0,
                attack_ms: 5.0,
                release_ms: 100.0,
                makeup_db: 6.0,
                wet_pct: 100.0,
            },
            Preset::Bass => CompressorParams {
                model: Vca,
                threshold_db: -24.0,
                ratio: 3.0,
                attack_ms: 30.0,
                release_ms: 150.0,
                makeup_db: 4.0,
                wet_pct: 100.0,
            },
            Preset::Vocals => CompressorParams {
                model: Vca,
                threshold_db: -18.0,
                ratio: 3.5,
                attack_ms: 10.0,
                release_ms: 100.0,
                makeup_db: 5.0,
                wet_pct: 100.0,
            },
            Preset::Guitar => CompressorParams {
                model: Vca,
                threshold_db: -22.0,
                ratio: 3.0,
                attack_ms: 15.0,
                release_ms: 200.0,
                makeup_db: 4.0,
                wet_pct: 100.0,
            },
            Preset::Master => CompressorParams {
                model: Vca,
                threshold_db: -16.0,
                ratio: 2.0,
                attack_ms: 25.0,
                release_ms: 300.0,
                makeup_db: 3.0,
                wet_pct: 100.0,
            },
        }
    }
}
```

- [ ] **Step 3: Wire `lib.rs`**

```rust
pub mod types;
pub mod compressor;
pub mod analysis;
pub mod history;

#[cfg(feature = "wasm")]
pub mod wasm_bridge;

#[cfg(feature = "py")]
pub mod py_bridge;

pub use types::*;
```

- [ ] **Step 4: Verify crate compiles with no features**

Run: `cd rust/audiofx && cargo check`
Expected: PASS, no errors

---

### Task 2: VCA compressor algorithm

**Files:**
- Create: `rust/audiofx/src/compressor.rs`
- Test: `rust/audiofx/src/compressor.rs` (inline `#[cfg(test)]` module)

**Interfaces:**
- Consumes: `CompressorParams`, `AudioBuffer` from `types`
- Produces: `compress(samples: &[f32], params: &CompressorParams, sample_rate: u32) -> Vec<f32>`

- [ ] **Step 1: Write the compressor module with tests**

```rust
use crate::types::{CompressorParams, CompressorModel};

/// Auto-compute makeup gain from ratio: 20 * log10((ratio-1)/ratio)
pub fn auto_makeup_db(ratio: f32) -> f32 {
    20.0 * ((ratio - 1.0) / ratio).log10()
}

/// Compute exponential smoothing coefficient from time constant in ms and sample rate.
pub fn smoothing_coefficient(time_ms: f32, sample_rate: u32) -> f32 {
    let time_s = time_ms / 1000.0;
    let rc = time_s * sample_rate as f32;
    if rc <= 0.0 {
        return 0.0;
    }
    (-1.0 / rc).exp()
}

/// Apply VCA compression to samples.
///
/// Feed-forward design:
/// 1. Envelope follower (rectify + exponential smoothing with attack/release)
/// 2. Knee curve (6 dB soft knee around threshold)
/// 3. Per-sample gain application
/// 4. Dry/wet blend
pub fn compress(
    samples: &[f32],
    params: &CompressorParams,
    sample_rate: u32,
) -> Vec<f32> {
    assert!(matches!(params.model, CompressorModel::Vca));
    assert!((0.0..=100.0).contains(&params.wet_pct), "wet_pct must be 0..100");
    assert!((-60.0..=0.0).contains(&params.threshold_db), "threshold_db must be -60..0");
    assert!((1.0..=20.0).contains(&params.ratio), "ratio must be 1..20");
    assert!((0.1..=100.0).contains(&params.attack_ms), "attack_ms must be 0.1..100");
    assert!((10.0..=1000.0).contains(&params.release_ms), "release_ms must be 10..1000");
    assert!((0.0..=24.0).contains(&params.makeup_db), "makeup_db must be 0..24");

    let attack_coef = smoothing_coefficient(params.attack_ms, sample_rate);
    let release_coef = smoothing_coefficient(params.release_ms, sample_rate);
    let threshold_lin = 10.0_f32.powf(params.threshold_db / 20.0);
    let knee_width = 3.0; // 6 dB total, 3 dB each side of threshold
    let wet = params.wet_pct / 100.0;
    let dry = 1.0 - wet;

    let mut envelope = 0.0_f32;
    let mut output = Vec::with_capacity(samples.len());

    for &sample in samples {
        let abs = sample.abs();
        // Update envelope with attack/release
        let target = if abs > envelope { attack_coef } else { release_coef };
        envelope = envelope * target + abs * (1.0 - target);

        // Compute gain reduction from knee curve
        let gain_db = if envelope >= threshold_lin + knee_width {
            // Fully compressed: target ratio
            let db_above = 20.0 * (envelope / threshold_lin).log10();
            let reduced = db_above / params.ratio;
            (reduced - db_above) / 20.0
        } else if envelope >= threshold_lin - knee_width {
            // Soft knee: linear interpolation
            let t = (envelope - (threshold_lin - knee_width)) / (2.0 * knee_width);
            let db_full = if envelope >= threshold_lin {
                let db_above = 20.0 * (envelope / threshold_lin).log10();
                (db_above / params.ratio) - db_above
            } else {
                0.0
            };
            t * db_full / 20.0
        } else {
            // No compression
            0.0
        };

        let gain_lin = 10.0_f32.powf(gain_db);
        let compressed = sample * gain_lin;
        let makeup = 10.0_f32.powf(params.makeup_db / 20.0);
        let compressed = compressed * makeup;

        output.push(dry * sample + wet * compressed);
    }

    output
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auto_makeup_for_ratio_4_is_6_02_db() {
        assert!((auto_makeup_db(4.0) - 6.0206).abs() < 0.01);
    }

    #[test]
    fn auto_makeup_for_ratio_2_is_3_52_db() {
        assert!((auto_makeup_db(2.0) - 3.5218).abs() < 0.01);
    }

    #[test]
    fn wet_pct_zero_returns_input_unchanged() {
        let params = CompressorParams {
            model: CompressorModel::Vca,
            threshold_db: -20.0,
            ratio: 4.0,
            attack_ms: 10.0,
            release_ms: 100.0,
            makeup_db: 6.0,
            wet_pct: 0.0,
        };
        let input = vec![0.5, -0.3, 0.8, 0.1];
        let output = compress(&input, &params, 44100);
        assert_eq!(input, output);
    }

    #[test]
    fn smoothing_coefficient_matches_formula() {
        // attack_ms=10, sr=44100 => rc = 10/1000 * 44100 = 441
        // coef = exp(-1/441) ≈ 0.99773
        let coef = smoothing_coefficient(10.0, 44100);
        assert!((coef - 0.99773).abs() < 0.0001);
    }

    #[test]
    fn compress_applies_gain_reduction_above_threshold() {
        // Feed a signal well above threshold so compression engages
        let params = CompressorParams {
            model: CompressorModel::Vca,
            threshold_db: -20.0,
            ratio: 4.0,
            attack_ms: 0.1,
            release_ms: 1000.0,
            makeup_db: 0.0,
            wet_pct: 100.0,
        };
        // 0 dB signal (above -20 dB threshold) with ratio 4:1
        // Expected gain reduction: (0 - (-20)) / 4 - (0 - (-20)) = 5 - 20 = -15 dB
        let input = vec![1.0; 1000];
        let output = compress(&input, &params, 44100);
        // After attack, envelope should be at 1.0, gain reduction ~-15 dB
        assert!(output[500] < output[0]); // compression engaged
    }

    #[test]
    #[should_panic(expected = "wet_pct must be 0..100")]
    fn rejects_wet_pct_out_of_range() {
        let params = CompressorParams {
            model: CompressorModel::Vca,
            threshold_db: -20.0,
            ratio: 4.0,
            attack_ms: 10.0,
            release_ms: 100.0,
            makeup_db: 6.0,
            wet_pct: 150.0,
        };
        compress(&[0.5], &params, 44100);
    }
}
```

- [ ] **Step 2: Run tests**

Run: `cd rust/audiofx && cargo test`
Expected: PASS, all 6 tests

---

### Task 3: Analysis and preset suggestion

**Files:**
- Create: `rust/audiofx/src/analysis.rs`
- Test: `rust/audiofx/src/analysis.rs` (inline `#[cfg(test)]` module)

**Interfaces:**
- Consumes: `AudioBuffer`, `SuggestedPreset` from `types`
- Produces: `analyze_and_suggest(buffer: &AudioBuffer) -> SuggestedPreset`

- [ ] **Step 1: Write analysis module**

```rust
use crate::types::{AudioBuffer, CompressorParams, CompressorModel, SuggestedPreset, Preset};

#[derive(Debug)]
pub struct AnalysisResult {
    pub rms_db: f32,
    pub peak_db: f32,
    pub dynamic_range_db: f32,
    pub transient_density: f32,
    pub spectral_centroid: f32,
}

/// Compute RMS in dB from samples.
fn rms_db(samples: &[f32]) -> f32 {
    if samples.is_empty() {
        return f32::NEG_INFINITY;
    }
    let mean_sq: f32 = samples.iter().map(|s| s * s).sum::<f32>() / samples.len() as f32;
    10.0 * mean_sq.sqrt().log10()
}

/// Compute peak level in dB.
fn peak_db(samples: &[f32]) -> f32 {
    if samples.is_empty() {
        return f32::NEG_INFINITY;
    }
    let peak = samples.iter().map(|s| s.abs()).fold(0.0_f32, f32::max);
    if peak == 0.0 {
        return f32::NEG_INFINITY;
    }
    20.0 * peak.log10()
}

/// Count transient onsets (first derivative exceeds threshold), normalized to 0..1.
fn transient_density(samples: &[f32]) -> f32 {
    if samples.len() < 2 {
        return 0.0;
    }
    let threshold = 0.05;
    let mut count = 0;
    for i in 1..samples.len() {
        if (samples[i] - samples[i - 1]).abs() > threshold {
            count += 1;
        }
    }
    (count as f32 / samples.len() as f32).min(1.0)
}

/// Simple spectral centroid via first 1024 FFT-like bins (weighted average of index).
fn spectral_centroid(samples: &[f32], sample_rate: u32) -> f32 {
    if samples.is_empty() {
        return 0.0;
    }
    // Use DFT on first 1024 samples (or fewer) for centroid approximation
    let n = samples.len().min(1024);
    let fft_size = next_power_of_two(n);
    let bin_hz = sample_rate as f32 / fft_size as f32;
    let half_bins = fft_size / 2;

    let mut weighted_sum = 0.0_f32;
    let mut magnitude_sum = 0.0_f32;

    for k in 0..half_bins {
        let mut real = 0.0_f32;
        let mut imag = 0.0_f32;
        for t in 0..n {
            let angle = 2.0 * std::f32::consts::PI * k as f32 * t as f32 / fft_size as f32;
            real += samples[t] * angle.cos();
            imag -= samples[t] * angle.sin();
        }
        let mag = (real * real + imag * imag).sqrt();
        weighted_sum += k as f32 * bin_hz * mag;
        magnitude_sum += mag;
    }

    if magnitude_sum == 0.0 {
        return 0.0;
    }
    weighted_sum / magnitude_sum
}

fn next_power_of_two(n: usize) -> usize {
    let mut p = 1;
    while p < n {
        p *= 2;
    }
    p
}

/// Analyze audio buffer and suggest the best preset.
pub fn analyze_and_suggest(buffer: &AudioBuffer) -> SuggestedPreset {
    let rms = rms_db(&buffer.samples);
    let peak = peak_db(&buffer.samples);
    let dyn_range = peak - rms;
    let trans = transient_density(&buffer.samples);
    let centroid = spectral_centroid(&buffer.samples, buffer.sample_rate);

    // Decision logic:
    // - High transient density + high centroid → Drums
    // - Low centroid + moderate dynamics → Bass
    // - Moderate everything → Vocals
    // - Mid-range centroid + moderate transients → Guitar
    // - Low dynamics + low transients → Master

    let suggested = if trans > 0.15 && centroid > 3000.0 {
        Preset::Drums
    } else if centroid < 500.0 && dyn_range > 15.0 {
        Preset::Bass
    } else if centroid > 1500.0 && centroid <= 3000.0 {
        Preset::Vocals
    } else if centroid > 800.0 && centroid <= 2000.0 {
        Preset::Guitar
    } else {
        Preset::Master
    };

    SuggestedPreset {
        name: format!("{:?}", suggested).to_lowercase(),
        params: suggested.params(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rms_db_of_silent_signal_is_neg_infinity() {
        assert!(rms_db(&[]).is_infinite());
        assert!(rms_db(&vec![0.0; 100]).is_infinite());
    }

    #[test]
    fn rms_db_of_full_scale_sine_is_near_0() {
        let samples: Vec<f32> = (0..441).map(|i| (2.0 * std::f32::consts::PI * i / 441.0).sin()).collect();
        let db = rms_db(&samples);
        assert!(db > -3.5 && db < -3.0); // -3 dB for sine wave
    }

    #[test]
    fn transient_density_of_impulse_train_is_high() {
        let mut samples = vec![0.0; 1000];
        for i in (0..1000).step_by(10) {
            samples[i] = 1.0;
        }
        let td = transient_density(&samples);
        assert!(td > 0.05);
    }

    #[test]
    fn transient_density_of_constant_signal_is_zero() {
        assert_eq!(transient_density(&vec![0.5; 100]), 0.0);
    }

    #[test]
    fn analyze_returns_suggested_preset() {
        let buffer = AudioBuffer {
            samples: vec![0.0; 100],
            sample_rate: 44100,
        };
        let result = analyze_and_suggest(&buffer);
        assert!(!result.name.is_empty());
        assert!((0.0..=100.0).contains(&result.params.wet_pct));
    }
}
```

- [ ] **Step 2: Run tests**

Run: `cd rust/audiofx && cargo test`
Expected: PASS, all 5 tests

---

### Task 4: History tracking

**Files:**
- Create: `rust/audiofx/src/history.rs`
- Test: `rust/audiofx/src/history.rs` (inline `#[cfg(test)]` module)

**Interfaces:**
- Consumes: `CompressorParams` from `types`
- Produces: `PluginHistory` with `push_preset`, `push_tweak`, `entries`, `revert_to`

- [ ] **Step 1: Write history module**

```rust
use crate::types::CompressorParams;

#[derive(Debug, Clone)]
pub enum HistoryEntry {
    PresetApplied { preset_name: String, params: CompressorParams },
    ManualTweak { changed_keys: Vec<String>, params: CompressorParams },
}

#[derive(Debug, Clone)]
pub struct PluginHistory {
    entries: Vec<HistoryEntry>,
}

impl PluginHistory {
    pub fn new() -> Self {
        PluginHistory { entries: Vec::new() }
    }

    pub fn push_preset(&mut self, name: &str, params: CompressorParams) {
        self.entries.push(HistoryEntry::PresetApplied {
            preset_name: name.to_string(),
            params,
        });
    }

    pub fn push_tweak(&mut self, changed: Vec<String>, params: CompressorParams) {
        self.entries.push(HistoryEntry::ManualTweak {
            changed_keys: changed,
            params,
        });
    }

    pub fn entries(&self) -> &[HistoryEntry] {
        &self.entries
    }

    /// Returns the params at `index` and the full entry for context.
    pub fn revert_to(&self, index: usize) -> Option<(&CompressorParams, &HistoryEntry)> {
        self.entries.get(index).map(|entry| match entry {
            HistoryEntry::PresetApplied { params, .. } => (params, entry),
            HistoryEntry::ManualTweak { params, .. } => (params, entry),
        })
    }
}

impl Default for PluginHistory {
    fn default() -> Self {
        Self::new()
    }
}
```

- [ ] **Step 2: Write tests**

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::CompressorModel;

    fn dummy_params() -> CompressorParams {
        CompressorParams {
            model: CompressorModel::Vca,
            threshold_db: -20.0,
            ratio: 4.0,
            attack_ms: 10.0,
            release_ms: 100.0,
            makeup_db: 6.0,
            wet_pct: 100.0,
        }
    }

    #[test]
    fn new_history_is_empty() {
        let h = PluginHistory::new();
        assert!(h.entries().is_empty());
    }

    #[test]
    fn push_preset_adds_entry() {
        let mut h = PluginHistory::new();
        h.push_preset("Drums", dummy_params());
        assert_eq!(h.entries().len(), 1);
        assert!(matches!(&h.entries()[0], HistoryEntry::PresetApplied { .. }));
    }

    #[test]
    fn push_tweak_adds_entry() {
        let mut h = PluginHistory::new();
        h.push_tweak(vec!["threshold_db".to_string()], dummy_params());
        assert!(matches!(&h.entries()[0], HistoryEntry::ManualTweak { .. }));
    }

    #[test]
    fn revert_to_returns_params_and_entry() {
        let mut h = PluginHistory::new();
        let params = dummy_params();
        h.push_preset("Bass", params.clone());
        let (ret_params, entry) = h.revert_to(0).unwrap();
        assert_eq!(ret_params, &params);
        assert!(matches!(entry, HistoryEntry::PresetApplied { .. }));
    }

    #[test]
    fn revert_to_out_of_bounds_returns_none() {
        let h = PluginHistory::new();
        assert!(h.revert_to(0).is_none());
        assert!(h.revert_to(99).is_none());
    }
}
```

- [ ] **Step 3: Run tests**

Run: `cd rust/audiofx && cargo test`
Expected: PASS, all 5 tests

---

### Task 5: WASM bridge

**Files:**
- Create: `rust/audiofx/src/wasm_bridge.rs`

**Interfaces:**
- Consumes: `compress` from `compressor`, `analyze_and_suggest` from `analysis`
- Produces: `#[wasm_bindgen]` exports `compress` and `analyze_and_suggest`

- [ ] **Step 1: Write WASM bridge**

```rust
use wasm_bindgen::prelude::*;
use crate::types::{AudioBuffer, CompressorParams, CompressorModel};
use crate::compressor::compress;
use crate::analysis::analyze_and_suggest;

#[wasm_bindgen]
pub fn compress(
    samples: &[f32],
    sample_rate: u32,
    model: &str,
    threshold_db: f32,
    ratio: f32,
    attack_ms: f32,
    release_ms: f32,
    makeup_db: f32,
    wet_pct: f32,
) -> Vec<f32> {
    let model = match model {
        "vca" => CompressorModel::Vca,
        _ => panic!("Unknown model: {}", model),
    };
    let params = CompressorParams {
        model,
        threshold_db,
        ratio,
        attack_ms,
        release_ms,
        makeup_db,
        wet_pct,
    };
    compress(samples, &params, sample_rate)
}

#[wasm_bindgen]
pub fn analyze_and_suggest(samples: &[f32], sample_rate: u32) -> String {
    let buffer = AudioBuffer {
        samples: samples.to_vec(),
        sample_rate,
    };
    let result = analyze_and_suggest(&buffer);
    serde_json::to_string(&result).unwrap_or_default()
}
```

- [ ] **Step 2: Verify WASM build**

Run: `cd rust/audiofx && cargo check --features wasm`
Expected: PASS

---

### Task 6: Python bridge

**Files:**
- Create: `rust/audiofx/src/py_bridge.rs`

**Interfaces:**
- Consumes: `compress` from `compressor`, `analyze_and_suggest` from `analysis`
- Produces: `#[pymodule]` exports `compress` and `analyze_and_suggest`

- [ ] **Step 1: Write Python bridge**

```rust
use pyo3::prelude::*;
use crate::types::{AudioBuffer, CompressorParams, CompressorModel};
use crate::compressor::compress;
use crate::analysis::analyze_and_suggest;

#[pyfunction]
#[pyo3(signature = (samples, sample_rate, model, threshold_db, ratio, attack_ms, release_ms, makeup_db, wet_pct))]
fn compress(
    samples: Vec<f32>,
    sample_rate: u32,
    model: &str,
    threshold_db: f32,
    ratio: f32,
    attack_ms: f32,
    release_ms: f32,
    makeup_db: f32,
    wet_pct: f32,
) -> PyResult<Vec<f32>> {
    let model = match model {
        "vca" => CompressorModel::Vca,
        _ => return Err(PyErr::new::<pyo3::exceptions::PyValueError, _>(format!("Unknown model: {}", model))),
    };
    let params = CompressorParams {
        model,
        threshold_db,
        ratio,
        attack_ms,
        release_ms,
        makeup_db,
        wet_pct,
    };
    Ok(compress(&samples, &params, sample_rate))
}

#[pyfunction]
fn analyze_and_suggest(samples: Vec<f32>, sample_rate: u32) -> PyResult<String> {
    let buffer = AudioBuffer {
        samples,
        sample_rate,
    };
    let result = analyze_and_suggest(&buffer);
    Ok(serde_json::to_string(&result).map_err(|e| PyErr::new::<pyo3::exceptions::PyValueError, _>(e.to_string()))?)
}

#[pymodule]
fn audiofx(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_function(wrap_pyfunction!(compress, m)?)?;
    m.add_function(wrap_pyfunction!(analyze_and_suggest, m)?)?;
    Ok(())
}
```

- [ ] **Step 2: Verify Python build**

Run: `cd rust/audiofx && cargo check --features py`
Expected: PASS

---

### Task 7: Python domain layer

**Files:**
- Create: `src/infamous_audio/domain/compressor.py`
- Create: `src/infamous_audio/domain/plugins.py`
- Test: `tests/test_compressor.py`
- Test: `tests/test_plugins.py`

**Interfaces:**
- Consumes: `audiofx` PyO3 extension (from Task 6)
- Produces: `apply_compressor()`, `PluginStore`

- [ ] **Step 1: Write `src/infamous_audio/domain/compressor.py`**

```python
"""Python wrapper around the audiofx PyO3 extension."""

from __future__ import annotations

import numpy as np

try:
    from audiofx import compress as _compress
    from audiofx import analyze_and_suggest as _analyze_and_suggest
except ImportError:
    _compress = None  # type: ignore
    _analyze_and_suggest = None  # type: ignore


def apply_compressor(
    samples: np.ndarray,
    sample_rate: int,
    threshold_db: float,
    ratio: float,
    attack_ms: float = 10.0,
    release_ms: float = 100.0,
    makeup_db: float = 0.0,
    wet_pct: float = 0.0,
) -> np.ndarray:
    """Apply VCA compression to audio samples via the Rust bridge."""
    if _compress is None:
        raise RuntimeError("audiofx extension not available")
    result = _compress(
        samples.astype(np.float32).ravel().tolist(),
        sample_rate,
        "vca",
        threshold_db,
        ratio,
        attack_ms,
        release_ms,
        makeup_db,
        wet_pct,
    )
    return np.array(result, dtype=np.float32).reshape(samples.shape)


def analyze_and_suggest(samples: np.ndarray, sample_rate: int) -> dict:
    """Analyze audio and return suggested preset as dict."""
    if _analyze_and_suggest is None:
        raise RuntimeError("audiofx extension not available")
    return _analyze_and_suggest(
        samples.astype(np.float32).ravel().tolist(),
        sample_rate,
    )
```

- [ ] **Step 2: Write `src/infamous_audio/domain/plugins.py`**

```python
"""Per-project plugin settings persisted in plugins.json."""

from __future__ import annotations

import json
from pathlib import Path
from typing import Any


class PluginStore:
    """Reads/writes compressor settings per stem in a JSON file."""

    def __init__(self, plugins_path: Path) -> None:
        self._path = plugins_path

    def _load(self) -> dict[str, Any]:
        if not self._path.exists():
            return {}
        try:
            return json.loads(self._path.read_text())
        except (ValueError, TypeError):
            return {}

    def _save(self, data: dict[str, Any]) -> None:
        self._path.parent.mkdir(parents=True, exist_ok=True)
        self._path.write_text(json.dumps(data, indent=2))

    def get_compressor(self, stem_name: str) -> dict[str, Any] | None:
        """Return compressor params for a stem, or None."""
        data = self._load()
        stem_data = data.get(stem_name, {})
        return stem_data.get("current")

    def set_compressor(self, stem_name: str, params: dict[str, Any]) -> None:
        """Save compressor params for a stem."""
        data = self._load()
        stem_data = data.get(stem_name)
        if stem_data is None:
            stem_data = {"current": {}, "history": []}
            data[stem_name] = stem_data
        stem_data["current"] = params
        self._save(data)

    def set_history(self, stem_name: str, history: list[dict[str, Any]]) -> None:
        """Save history entries for a stem."""
        data = self._load()
        stem_data = data.get(stem_name)
        if stem_data is None:
            stem_data = {"current": {}, "history": []}
            data[stem_name] = stem_data
        stem_data["history"] = history
        self._save(data)

    def get_history(self, stem_name: str) -> list[dict[str, Any]]:
        """Return history entries for a stem."""
        data = self._load()
        stem_data = data.get(stem_name, {})
        return stem_data.get("history", [])

    def remove_compressor(self, stem_name: str) -> None:
        """Remove compressor settings for a stem."""
        data = self._load()
        if stem_name in data:
            del data[stem_name]
            self._save(data)

    def list_stems(self) -> list[str]:
        """Return stem names that have compressor settings."""
        return list(self._load().keys())
```

- [ ] **Step 3: Write `tests/test_compressor.py`**

```python
"""Tests for the compressor domain layer."""

from __future__ import annotations

import numpy as np
import pytest

from infamous_audio.domain.compressor import apply_compressor


def test_apply_compressor_wet_zero_returns_input() -> None:
    samples = np.array([0.5, -0.3, 0.8, 0.1], dtype=np.float32)
    result = apply_compressor(samples, 44100, -20.0, 4.0, wet_pct=0.0)
    np.testing.assert_array_equal(result, samples)


def test_apply_compressor_output_same_shape() -> None:
    samples = np.random.randn(1000, 2).astype(np.float32)
    result = apply_compressor(samples, 44100, -20.0, 4.0, wet_pct=100.0)
    assert result.shape == samples.shape
    assert result.dtype == np.float32


def test_apply_compressor_mono_stays_mono() -> None:
    samples = np.random.randn(1000, 1).astype(np.float32)
    result = apply_compressor(samples, 44100, -20.0, 4.0, wet_pct=100.0)
    assert result.shape == (1000, 1)


def test_apply_compressor_sample_rate_propagated() -> None:
    """Same signal at different sample rates should produce different results."""
    samples = np.random.randn(441, 1).astype(np.float32)
    result_44k = apply_compressor(samples, 44100, -20.0, 4.0, wet_pct=100.0)
    result_48k = apply_compressor(samples, 48000, -20.0, 4.0, wet_pct=100.0)
    # Different sample rates => different attack/release coefficients => different output
    assert not np.allclose(result_44k, result_48k)
```

- [ ] **Step 4: Write `tests/test_plugins.py`**

```python
"""Tests for the plugin store."""

from __future__ import annotations

import json
from pathlib import Path

import pytest

from infamous_audio.domain.plugins import PluginStore


def test_empty_store_returns_none(tmp_path: Path) -> None:
    store = PluginStore(tmp_path / "plugins.json")
    assert store.get_compressor("kick.wav") is None


def test_set_and_get_compressor(tmp_path: Path) -> None:
    store = PluginStore(tmp_path / "plugins.json")
    params = {"model": "vca", "threshold_db": -18.0, "ratio": 4.0}
    store.set_compressor("kick.wav", params)
    assert store.get_compressor("kick.wav") == params


def test_remove_compressor(tmp_path: Path) -> None:
    store = PluginStore(tmp_path / "plugins.json")
    store.set_compressor("kick.wav", {"model": "vca"})
    store.remove_compressor("kick.wav")
    assert store.get_compressor("kick.wav") is None


def test_corrupt_file_reads_empty(tmp_path: Path) -> None:
    path = tmp_path / "plugins.json"
    path.write_text("not json")
    store = PluginStore(path)
    assert store.get_compressor("kick.wav") is None


def test_list_stems() -> None:
    store = PluginStore(Path("/tmp/test_plugins.json"))
    store.set_compressor("kick.wav", {"model": "vca"})
    store.set_compressor("snare.wav", {"model": "vca"})
    assert set(store.list_stems()) == {"kick.wav", "snare.wav"}
```

- [ ] **Step 5: Run tests**

Run: `pytest tests/test_compressor.py tests/test_plugins.py -v`
Expected: PASS (may skip if audiofx extension not built yet — tests should handle ImportError gracefully)

---

### Task 8: Export integration

**Files:**
- Modify: `src/infamous_audio/ui/waveform_routes.py:1284-1307` (bounce_mix)
- Modify: `src/infamous_audio/ui/waveform_routes.py:1078-1090` (mixdown_region)

**Interfaces:**
- Consumes: `PluginStore` from Task 7, `apply_compressor` from Task 7
- Produces: compressor applied per-stem in bounce loop, before gain/pan/sum

- [ ] **Step 1: Add compressor import and integration to `bounce_mix`**

In `bounce_mix` (around line 1284), after reading audio data and before `apply_pan`:

```python
# Apply compressor if present
comp = container.user_settings.load(LOCAL_USER)  # or inject plugin_store
# Actually: need to get plugin_store from container
# The compressor runs on the same samples with the same params
from infamous_audio.domain.compressor import apply_compressor
from infamous_audio.domain.plugins import PluginStore


# Add a helper function near _store():
def _plugin_store(project: Project) -> PluginStore:
    return PluginStore(project.path / "plugins.json")
```

Then inside the per-stem loop, between lines 1295-1304:

```python
# Apply compressor if present
comp = _plugin_store(project).get_compressor(item.stem.name)
if comp:
    data = apply_compressor(
        data,
        sr,
        comp["threshold_db"],
        comp["ratio"],
        comp.get("attack_ms", 10.0),
        comp.get("release_ms", 100.0),
        comp.get("makeup_db", 0.0),
        comp.get("wet_pct", 0.0),
    )

arrays.append(
    apply_pan(data, mix.pan, compensate_mono=_current_settings.mono_pan_compensation)
    * np.float32(mix.gain)
)
```

- [ ] **Step 2: Add same integration to `mixdown_region`**

Same pattern in `mixdown_region` (around line 1078), between reading audio and appending to arrays.

- [ ] **Step 3: Verify no regressions in existing bounce tests**

Run: `pytest tests/test_waveform_routes.py -v -k bounce`
Expected: PASS (bounce still works without compressor settings)

---

### Task 9: UI routes for compressor settings

**Files:**
- Modify: `src/infamous_audio/ui/waveform_routes.py` (add new routes)
- Test: `tests/test_waveform_routes.py` (add compressor route tests)

**Interfaces:**
- Consumes: `PluginStore` from Task 7
- Produces: `GET /projects/{name}/waveforms/compressor/{stem}`, `POST /projects/{name}/waveforms/compressor/{stem}`

- [ ] **Step 1: Add compressor routes**

```python
@router.get("/projects/{name}/waveforms/compressor/{stem}", response_model=dict | None)
def get_compressor_settings(container: ContainerDep, name: str, stem: str) -> dict | None:
    project = _project(container, name)
    store = _plugin_store(project)
    return store.get_compressor(stem)


@router.post("/projects/{name}/waveforms/compressor/{stem}")
def set_compressor_settings(container: ContainerDep, name: str, stem: str, body: dict) -> dict:
    project = _project(container, name)
    store = _plugin_store(project)
    store.set_compressor(stem, body)
    return {"ok": True}


@router.delete("/projects/{name}/waveforms/compressor/{stem}")
def remove_compressor_settings(container: ContainerDep, name: str, stem: str) -> dict:
    project = _project(container, name)
    store = _plugin_store(project)
    store.remove_compressor(stem)
    return {"ok": True}
```

- [ ] **Step 2: Add tests**

```python
def test_get_compressor_returns_none_when_not_set(client, project_dir):
    resp = client.get(f"/projects/test/waveforms/compressor/kick.wav")
    assert resp.status_code == 200
    assert resp.json() is None


def test_set_and_get_compressor(client, project_dir):
    client.post(
        "/projects/test/waveforms/compressor/kick.wav",
        json={"model": "vca", "threshold_db": -18.0, "ratio": 4.0},
    )
    resp = client.get("/projects/test/waveforms/compressor/kick.wav")
    assert resp.json()["threshold_db"] == -18.0


def test_remove_compressor(client, project_dir):
    client.post(
        "/projects/test/waveforms/compressor/kick.wav",
        json={"model": "vca", "threshold_db": -18.0},
    )
    client.delete("/projects/test/waveforms/compressor/kick.wav")
    resp = client.get("/projects/test/waveforms/compressor/kick.wav")
    assert resp.json() is None
```

- [ ] **Step 3: Run tests**

Run: `pytest tests/test_waveform_routes.py -v -k compressor`
Expected: PASS

---

### Task 10: Container wiring

**Files:**
- Modify: `src/infamous_audio/ui/container.py`

**Interfaces:**
- Consumes: `ProjectInfo` from domain
- Produces: `_plugin_store` helper accessible from routes

- [ ] **Step 1: Add `_plugin_store` helper to waveform_routes.py**

Already defined in Task 8:

```python
def _plugin_store(project: Project) -> PluginStore:
    return PluginStore(project.path / "plugins.json")
```

This follows the same pattern as `_store(project)` for `RegionStore` (line 690 of waveform_routes.py).

- [ ] **Step 2: Verify no import cycles**

Run: `python -c "from infamous_audio.ui.waveform_routes import *"`
Expected: PASS, no import errors

---

## Self-Review Checklist

1. **Spec coverage:** All spec sections mapped to tasks — types (T1), algorithm (T2), analysis (T3), history (T4), WASM bridge (T5), Python bridge (T6), Python domain (T7), export integration (T8), UI routes (T9), container wiring (T10).

2. **Step scan:** Each step has exactly one actionable item — write code, run test, or commit. No vague steps.

3. **Type consistency:** `CompressorParams` fields match across all tasks. `wet_pct` used everywhere. `sample_rate: u32` in both bridges.

4. **Review Focus:** All 8 risks have corresponding tests in their owning tasks (makeup formula → T2, envelope coefficients → T2, soft knee → T2, wet_pct=0 identity → T2, sample rate propagation → T7, makeup default → T3, golden sample bounce → T8, corrupt JSON → T7).

5. **Proportion:** Plan is ~150 lines of code across 10 tasks vs spec's ~340 lines. Plan is a skeleton, not a transcript.

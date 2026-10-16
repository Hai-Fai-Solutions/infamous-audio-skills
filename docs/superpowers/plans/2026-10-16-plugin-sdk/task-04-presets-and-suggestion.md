# Task 4 — Compressor factory presets and the `mir` preset suggestion

> This is Task 4 of the plugin SDK plan. Tasks run test-first, in order. Global constraints,
> design decisions, review focus and the file structure live in
> [`shared-constraints.md`](shared-constraints.md); the index is [`README.md`](README.md).

### Task 4: Compressor factory presets and the `mir` preset suggestion

**Files:**
- Create: `crates/dsp/src/compressor/preset.rs`, `crates/mir/src/preset_suggestion.rs`
- Modify: `crates/dsp/src/compressor/mod.rs`, `crates/dsp/src/lib.rs`,
  `crates/mir/src/lib.rs`

**Interfaces:**
- Consumes: `infamous_units::{Db, Milliseconds, SampleRate}` and Task 2's
  `CompressorSettings { threshold: Db, ratio: f32, attack: Milliseconds, release: Milliseconds,
  makeup: Db, wet_pct: f32 }` with `CompressorSettings::clamped(self) -> Self`; layer rule
  `mir` → `dsp`, `units`. The algorithm of record is `rust/audiofx/src/analysis.rs`, still in
  the repository.
- Produces (`infamous_dsp`): `enum CompressorPreset { Drums, Bass, Vocals, Guitar, Master }`,
  `CompressorPreset::ALL: [CompressorPreset; 5]`, `CompressorPreset::name(self) -> &'static str`,
  `CompressorPreset::settings(self) -> CompressorSettings`.
- Produces (`infamous_mir`): `struct SignalFeatures { rms_db, peak_db, dynamic_range_db,
  transient_density, spectral_centroid_hz }` (all public `f32`),
  `analyse(samples: &[f32], rate: SampleRate) -> SignalFeatures`,
  `choose_preset(f: &SignalFeatures) -> CompressorPreset`,
  `suggest_compressor_preset(samples: &[f32], rate: SampleRate) -> CompressorPreset`.

Two ports hang off Task 2's compressor: the five v0.11.0 factory presets in `dsp` and the
suggestion logic in `mir`. The algorithm of record is `rust/audiofx/src/analysis.rs`, still in
the repository, and its quirks are deliberate — the level figure is `10·log10` of the RMS
amplitude (not the usual `20·log10`) and the decision rules run in a fixed order. Copy both as
they are, so the new app suggests the preset the old app suggested.

- [x] **Step 1: Write the failing tests**

Create both module files with only their `#[cfg(test)]` modules (below) and wire them in. In
`crates/dsp/src/compressor/mod.rs`, the declarations after the doc comment become:

```rust
mod preset;
mod settings;

pub use preset::CompressorPreset;

pub use settings::{
    ATTACK_RANGE, CompressorSettings, MAKEUP_RANGE, RATIO_RANGE, RELEASE_RANGE, THRESHOLD_MAX,
    THRESHOLD_MIN, WET_RANGE, auto_makeup,
};
```

In `crates/dsp/src/lib.rs`, Task 2's `pub use compressor::{` list gains `CompressorPreset,`:

```rust
pub use compressor::{
    ATTACK_RANGE, Compressor, CompressorPreset, CompressorSettings, MAKEUP_RANGE, RATIO_RANGE,
    RELEASE_RANGE, THRESHOLD_MAX, THRESHOLD_MIN, WET_RANGE, auto_makeup,
};
```

In `crates/mir/src/lib.rs`, keep the two doc-comment lines and append:

```rust
mod preset_suggestion;

pub use preset_suggestion::{SignalFeatures, analyse, choose_preset, suggest_compressor_preset};
```

`crates/dsp/src/compressor/preset.rs`:

```rust
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_preset_is_inside_the_ranges() {
        for preset in CompressorPreset::ALL {
            let s = preset.settings();
            assert_eq!(s.clamped(), s, "{}", preset.name());
        }
    }

    #[test]
    fn drums_match_the_v0_11_0_table() {
        let s = CompressorPreset::Drums.settings();
        assert_eq!(s.threshold, Db(-20.0));
        assert_eq!(s.ratio, 4.0);
        assert_eq!(s.attack, Milliseconds(5.0));
        assert_eq!(s.release, Milliseconds(100.0));
        assert_eq!(s.makeup, Db(6.0));
        assert_eq!(s.wet_pct, 100.0);
    }

    #[test]
    fn names_are_unique() {
        let mut names: Vec<_> = CompressorPreset::ALL.iter().map(|p| p.name()).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), CompressorPreset::ALL.len());
    }
}
```

`crates/mir/src/preset_suggestion.rs`:

```rust
#[cfg(test)]
mod tests {
    use super::*;

    fn features(density: f32, centroid: f32, range: f32) -> SignalFeatures {
        SignalFeatures {
            rms_db: -20.0,
            peak_db: -20.0 + range,
            dynamic_range_db: range,
            transient_density: density,
            spectral_centroid_hz: centroid,
        }
    }

    #[test]
    fn silence_has_infinite_negative_levels() {
        assert!(rms_db(&[]).is_infinite());
        assert!(rms_db(&[0.0; 100]).is_infinite());
        assert!(peak_db(&[0.0; 100]).is_infinite());
    }

    #[test]
    fn a_full_scale_sine_has_the_v0_11_0_rms_figure() {
        let sine: Vec<f32> = (0..441)
            .map(|i| (2.0 * std::f32::consts::PI * i as f32 / 441.0).sin())
            .collect();
        let db = rms_db(&sine);
        assert!(db > -2.0 && db < -1.0, "{db}");
        assert!(peak_db(&sine).abs() < 0.01);
    }

    #[test]
    fn an_impulse_train_is_transient_and_a_constant_is_not() {
        let mut train = vec![0.0_f32; 1_000];
        for i in (0..1_000).step_by(10) {
            train[i] = 1.0;
        }
        assert!(transient_density(&train) > 0.05);
        assert_eq!(transient_density(&[0.5; 100]), 0.0);
        assert_eq!(transient_density(&[0.5]), 0.0);
    }

    #[test]
    fn the_centroid_of_a_sine_is_near_its_frequency() {
        let rate = SampleRate(48_000);
        let sine: Vec<f32> = (0..1_024)
            .map(|n| (2.0 * std::f32::consts::PI * 1_500.0 * n as f32 / 48_000.0).sin())
            .collect();
        let centroid = spectral_centroid(&sine, rate);
        assert!((centroid - 1_500.0).abs() < 200.0, "{centroid}");
        assert_eq!(spectral_centroid(&[], rate), 0.0);
    }

    #[test]
    fn the_rules_pick_the_documented_presets() {
        assert_eq!(
            choose_preset(&features(0.2, 4_000.0, 10.0)),
            CompressorPreset::Drums
        );
        assert_eq!(
            choose_preset(&features(0.0, 200.0, 20.0)),
            CompressorPreset::Bass
        );
        assert_eq!(
            choose_preset(&features(0.0, 2_000.0, 10.0)),
            CompressorPreset::Vocals
        );
        assert_eq!(
            choose_preset(&features(0.0, 1_000.0, 10.0)),
            CompressorPreset::Guitar
        );
        assert_eq!(
            choose_preset(&features(0.0, 100.0, 5.0)),
            CompressorPreset::Master
        );
    }

    #[test]
    fn silence_suggests_the_master_preset() {
        let preset = suggest_compressor_preset(&[0.0; 512], SampleRate(48_000));
        assert_eq!(preset, CompressorPreset::Master);
    }
}
```

- [x] **Step 2: Run to verify failure**

Run: `cargo test -p infamous-dsp -p infamous-mir`
Expected: FAIL to compile — in `dsp`'s `preset` tests, `CompressorPreset` does not exist yet
(`use super::*` resolves to an empty module); in `mir`'s `preset_suggestion` tests,
`SignalFeatures`, `rms_db`, `peak_db`, `transient_density`, `spectral_centroid`,
`choose_preset` and `suggest_compressor_preset` are not found.

- [x] **Step 3: Implement**

`crates/dsp/src/compressor/preset.rs`, above the tests already in the file:

```rust
//! Factory presets of the compressor (the five of v0.11.0).

use infamous_units::{Db, Milliseconds};

use super::CompressorSettings;

/// A named starting point for a kind of material.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CompressorPreset {
    /// Drums and percussion.
    Drums,
    /// Bass guitar and bass synths.
    Bass,
    /// Vocals.
    Vocals,
    /// Guitars.
    Guitar,
    /// Gentle glue for a full mix.
    Master,
}

impl CompressorPreset {
    /// Every preset, in display order.
    pub const ALL: [Self; 5] = [
        Self::Drums,
        Self::Bass,
        Self::Vocals,
        Self::Guitar,
        Self::Master,
    ];

    /// Lower-case name, as v0.11.0 reported it.
    pub fn name(self) -> &'static str {
        match self {
            Self::Drums => "drums",
            Self::Bass => "bass",
            Self::Vocals => "vocals",
            Self::Guitar => "guitar",
            Self::Master => "master",
        }
    }

    /// The settings of this preset (a fully wet compressor).
    pub fn settings(self) -> CompressorSettings {
        let (threshold, ratio, attack, release, makeup) = match self {
            Self::Drums => (-20.0, 4.0, 5.0, 100.0, 6.0),
            Self::Bass => (-24.0, 3.0, 30.0, 150.0, 4.0),
            Self::Vocals => (-18.0, 3.5, 10.0, 100.0, 5.0),
            Self::Guitar => (-22.0, 3.0, 15.0, 200.0, 4.0),
            Self::Master => (-16.0, 2.0, 25.0, 300.0, 3.0),
        };
        CompressorSettings {
            threshold: Db(threshold),
            ratio,
            attack: Milliseconds(attack),
            release: Milliseconds(release),
            makeup: Db(makeup),
            wet_pct: 100.0,
        }
    }
}
```

`crates/mir/src/preset_suggestion.rs`, above the tests already in the file:

```rust
//! Suggests a compressor preset from a short excerpt of a stem (port of v0.11.0 `analysis.rs`).
//!
//! The formulas, including the 10·log10 "RMS" level and the thresholds of the decision rules, are
//! kept as they were so that suggestions stay the same as in v0.11.0.

use infamous_dsp::CompressorPreset;
use infamous_units::SampleRate;

/// Number of samples used for the spectral centroid.
const CENTROID_WINDOW: usize = 1_024;

/// Signal features that drive the suggestion.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SignalFeatures {
    /// RMS level in v0.11.0's unit (10·log10 of the RMS amplitude); −∞ for silence.
    pub rms_db: f32,
    /// Peak level in dBFS; −∞ for silence.
    pub peak_db: f32,
    /// `peak_db − rms_db`.
    pub dynamic_range_db: f32,
    /// Share of samples whose first difference exceeds 0.05, 0…1.
    pub transient_density: f32,
    /// Spectral centroid in hertz of the first 1024 samples.
    pub spectral_centroid_hz: f32,
}

fn rms_db(samples: &[f32]) -> f32 {
    if samples.is_empty() {
        return f32::NEG_INFINITY;
    }
    let mean_square: f32 = samples.iter().map(|s| s * s).sum::<f32>() / samples.len() as f32;
    10.0 * mean_square.sqrt().log10()
}

fn peak_db(samples: &[f32]) -> f32 {
    let peak = samples.iter().map(|s| s.abs()).fold(0.0_f32, f32::max);
    if peak == 0.0 {
        return f32::NEG_INFINITY;
    }
    20.0 * peak.log10()
}

fn transient_density(samples: &[f32]) -> f32 {
    if samples.len() < 2 {
        return 0.0;
    }
    let count = samples
        .windows(2)
        .filter(|w| (w[1] - w[0]).abs() > 0.05)
        .count();
    (count as f32 / samples.len() as f32).min(1.0)
}

fn spectral_centroid(samples: &[f32], rate: SampleRate) -> f32 {
    if samples.is_empty() {
        return 0.0;
    }
    let n = samples.len().min(CENTROID_WINDOW);
    let fft_size = n.next_power_of_two();
    let bin_hz = rate.0 as f32 / fft_size as f32;
    let mut weighted = 0.0_f32;
    let mut total = 0.0_f32;
    for k in 0..fft_size / 2 {
        let (mut real, mut imag) = (0.0_f32, 0.0_f32);
        for (t, sample) in samples[..n].iter().enumerate() {
            let angle = 2.0 * std::f32::consts::PI * k as f32 * t as f32 / fft_size as f32;
            real += sample * angle.cos();
            imag -= sample * angle.sin();
        }
        let magnitude = (real * real + imag * imag).sqrt();
        weighted += k as f32 * bin_hz * magnitude;
        total += magnitude;
    }
    if total == 0.0 { 0.0 } else { weighted / total }
}

/// Measures the features of an excerpt.
pub fn analyse(samples: &[f32], rate: SampleRate) -> SignalFeatures {
    let rms = rms_db(samples);
    let peak = peak_db(samples);
    SignalFeatures {
        rms_db: rms,
        peak_db: peak,
        dynamic_range_db: peak - rms,
        transient_density: transient_density(samples),
        spectral_centroid_hz: spectral_centroid(samples, rate),
    }
}

/// The decision rules of v0.11.0, in order.
pub fn choose_preset(f: &SignalFeatures) -> CompressorPreset {
    let centroid = f.spectral_centroid_hz;
    if f.transient_density > 0.15 && centroid > 3_000.0 {
        CompressorPreset::Drums
    } else if centroid < 500.0 && f.dynamic_range_db > 15.0 {
        CompressorPreset::Bass
    } else if centroid > 1_500.0 && centroid <= 3_000.0 {
        CompressorPreset::Vocals
    } else if centroid > 800.0 && centroid <= 2_000.0 {
        CompressorPreset::Guitar
    } else {
        CompressorPreset::Master
    }
}

/// Analyses `samples` and picks a preset.
pub fn suggest_compressor_preset(samples: &[f32], rate: SampleRate) -> CompressorPreset {
    choose_preset(&analyse(samples, rate))
}
```

- [x] **Step 4: Run to verify they pass**

Run: `cargo test -p infamous-dsp -p infamous-mir`
Expected: PASS — all nine tests above: the three in `preset` and the six in
`preset_suggestion`.

- [x] **Step 5: Lint and commit**

Run: `cargo clippy --workspace --all-targets --all-features -- -D warnings`, then
`cargo fmt --all --check` and `cargo xtask arch-check`.
Expected: clean; `mise run rs-check` (the README rule) is green too. Both new files document
every public item, and `mir` → `dsp`, `units` is a dependency the layer rules allow.

```bash
git add crates/dsp/src crates/mir/src
git commit -m "feat(dsp): add compressor factory presets and preset suggestion"
```

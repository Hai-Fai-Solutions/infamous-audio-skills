# Task 2 — port the v0.11.0 compressor into `crates/dsp`

> **Superseded 2026-10-18** by [`../2026-10-18-compressor-db-knee.md`](../2026-10-18-compressor-db-knee.md):
> the bit-identical v0.11.0 curve and its golden fixtures were replaced by a dB-domain soft knee.
> Kept as the historical record of how the port was verified.

> This is Task 2 of the plugin SDK plan. Tasks run test-first, in order. Global constraints,
> design decisions, review focus and the file structure live in
> [`shared-constraints.md`](shared-constraints.md); the index and the orchestrator prompt are
> [`README.md`](README.md).

### Task 2: port the v0.11.0 compressor into `crates/dsp`

**Files:**
- Create: `crates/dsp/src/compressor/mod.rs`, `crates/dsp/src/compressor/settings.rs`
- Modify: `crates/dsp/src/lib.rs`, `crates/units/src/lib.rs`

**Interfaces:**
- Consumes: `infamous_units::{Db, Milliseconds, SampleRate}` (`Milliseconds` is added by this
  task), `crate::ramp::Ramp`, `crate::effect::{AudioEffect, ChannelSupport}`.
- Produces (`infamous_dsp`):
  - `Compressor::new(SampleRate, CompressorSettings) -> Compressor`,
    `settings(&self) -> CompressorSettings`, `set_settings(&mut self, CompressorSettings)`,
    `process_mono(&mut self, &mut [f32])`, `process_stereo(&mut self, &mut [f32], &mut [f32])`,
    plus `impl AudioEffect for Compressor` (`channel_support() == ChannelSupport::Either`,
    `latency() == 0`, `reset()`, `process()`).
  - `CompressorSettings { threshold: Db, ratio: f32, attack: Milliseconds, release:
    Milliseconds, makeup: Db, wet_pct: f32 }` with `Default` and `clamped(self) -> Self`.
  - `THRESHOLD_MIN: Db`, `THRESHOLD_MAX: Db`, `RATIO_RANGE: (f32, f32)`,
    `ATTACK_RANGE: (Milliseconds, Milliseconds)`, `RELEASE_RANGE: (Milliseconds, Milliseconds)`,
    `MAKEUP_RANGE: (Db, Db)`, `WET_RANGE: (f32, f32)`, `auto_makeup(ratio: f32) -> Db`.
  - `infamous_units::Milliseconds(pub f32)` with `to_seconds(self) -> Seconds`.

**The algorithm of record is v0.11.0.** The code being ported is
`rust/audiofx/src/compressor.rs` (`compress`, `smoothing_coefficient`, `auto_makeup_db`) with
its parameter shape in `rust/audiofx/src/types.rs` (`CompressorParams`, `Preset::params`);
`cargo test --manifest-path rust/audiofx/Cargo.toml` still runs in CI. The port must be
bit-identical: the soft knee is computed on the linear envelope instead of in dB ("curve V1"),
and the tests below assert exactly that against a verbatim copy of the old function. Two
deliberate differences: the old panicking range `assert!`s become `CompressorSettings::clamped`,
and the allocating `compress(&[f32]) -> Vec<f32>` becomes in-place `process_mono` /
`process_stereo` so `process` never allocates. Golden fixtures against the real v0.11.0
binaries are Task 3; presets are Task 4 — this task creates only `mod.rs` and `settings.rs`, so
do **not** add `mod preset;`, `pub use preset::CompressorPreset;` or `CompressorPreset` to the
`lib.rs` export yet. `crates/dsp/Cargo.toml` already has `infamous-units.workspace = true`;
run `grep infamous-units crates/dsp/Cargo.toml` to confirm and change nothing.

- [x] **Step 1: Write the failing tests**

Five edits, all test code and module wiring.

`crates/units/src/lib.rs` — add this test to the existing `mod tests`, directly after
`seconds_and_frames_convert_at_a_rate`:

```rust
    #[test]
    fn milliseconds_convert_to_seconds() {
        assert!((Milliseconds(250.0).to_seconds().0 - 0.25).abs() < 1e-12);
    }
```

`crates/dsp/src/lib.rs` — declare the module before `mod crossfade;`, and add the re-export
before `pub use crossfade::{Crossfade, FadeShape};`:

```rust
mod compressor;
```

```rust
pub use compressor::{
    ATTACK_RANGE, Compressor, CompressorSettings, MAKEUP_RANGE, RATIO_RANGE, RELEASE_RANGE,
    THRESHOLD_MAX, THRESHOLD_MIN, WET_RANGE, auto_makeup,
};
```

`crates/dsp/src/compressor/mod.rs` — create it with the module doc, the `settings` wiring and
only its `#[cfg(test)]` module:

```rust
//! A VCA feed-forward compressor, level-compatible with infamous-audio v0.11.0.
//!
//! The gain computer reproduces the v0.11.0 curve ("curve V1") exactly, including its soft knee
//! that is computed on the linear envelope instead of in dB. Keep it that way: the golden tests
//! compare against v0.11.0 output. A corrected curve would be a new, versioned option.

mod settings;

pub use settings::{
    ATTACK_RANGE, CompressorSettings, MAKEUP_RANGE, RATIO_RANGE, RELEASE_RANGE, THRESHOLD_MAX,
    THRESHOLD_MIN, WET_RANGE, auto_makeup,
};

#[cfg(test)]
mod tests {
    use super::*;
    use infamous_units::Db;

    /// The v0.11.0 algorithm, verbatim apart from the range asserts.
    fn legacy(samples: &[f32], p: &CompressorSettings, sample_rate: u32) -> Vec<f32> {
        fn coef(time_ms: f32, sample_rate: u32) -> f32 {
            let rc = (time_ms / 1000.0) * sample_rate as f32;
            if rc <= 0.0 { 0.0 } else { (-1.0 / rc).exp() }
        }
        let attack_coef = coef(p.attack.0, sample_rate);
        let release_coef = coef(p.release.0, sample_rate);
        let threshold_lin = 10.0_f32.powf(p.threshold.0 / 20.0);
        let knee_width = 3.0;
        let wet = p.wet_pct / 100.0;
        let dry = 1.0 - wet;
        let mut envelope = 0.0_f32;
        let mut output = Vec::with_capacity(samples.len());
        for &sample in samples {
            let abs = sample.abs();
            let target = if abs > envelope {
                attack_coef
            } else {
                release_coef
            };
            envelope = envelope * target + abs * (1.0 - target);
            let gain_db = if envelope >= threshold_lin + knee_width {
                let db_above = 20.0 * (envelope / threshold_lin).log10();
                let reduced = db_above / p.ratio;
                (reduced - db_above) / 20.0
            } else if envelope >= threshold_lin - knee_width {
                let t = (envelope - (threshold_lin - knee_width)) / (2.0 * knee_width);
                let db_full = if envelope >= threshold_lin {
                    let db_above = 20.0 * (envelope / threshold_lin).log10();
                    (db_above / p.ratio) - db_above
                } else {
                    0.0
                };
                t * db_full / 20.0
            } else {
                0.0
            };
            let gain_lin = 10.0_f32.powf(gain_db);
            let compressed = sample * gain_lin;
            let makeup = 10.0_f32.powf(p.makeup.0 / 20.0);
            let compressed = compressed * makeup;
            output.push(dry * sample + wet * compressed);
        }
        output
    }

    fn noise(len: usize, seed: u32) -> Vec<f32> {
        let mut state = seed;
        (0..len)
            .map(|_| {
                state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                ((state >> 8) as f32 / 8_388_608.0 - 1.0) * 0.9
            })
            .collect()
    }

    fn settings() -> CompressorSettings {
        CompressorSettings {
            threshold: Db(-20.0),
            ratio: 4.0,
            attack: Milliseconds(5.0),
            release: Milliseconds(100.0),
            makeup: Db(6.0),
            wet_pct: 100.0,
        }
    }

    #[test]
    fn mono_output_is_bit_identical_to_v0_11_0() {
        let input = noise(48_000, 7);
        let expected = legacy(&input, &settings(), 48_000);
        let mut actual = input;
        Compressor::new(SampleRate(48_000), settings()).process_mono(&mut actual);
        assert_eq!(actual, expected);
    }

    #[test]
    fn wet_zero_is_the_identity() {
        let input = noise(1_000, 3);
        let mut out = input.clone();
        let s = CompressorSettings {
            wet_pct: 0.0,
            ..settings()
        };
        Compressor::new(SampleRate(44_100), s).process_mono(&mut out);
        assert_eq!(out, input);
    }

    #[test]
    fn block_size_does_not_change_the_output() {
        let input = noise(5_000, 11);
        let mut whole = input.clone();
        Compressor::new(SampleRate(48_000), settings()).process_mono(&mut whole);
        for block in [1_usize, 64, 333, 4_096] {
            let mut split = input.clone();
            let mut c = Compressor::new(SampleRate(48_000), settings());
            for chunk in split.chunks_mut(block) {
                c.process_mono(chunk);
            }
            assert_eq!(split, whole, "block {block}");
        }
    }

    #[test]
    fn identical_stereo_channels_match_the_mono_result() {
        let input = noise(4_000, 5);
        let mut mono = input.clone();
        Compressor::new(SampleRate(48_000), settings()).process_mono(&mut mono);
        let (mut l, mut r) = (input.clone(), input);
        Compressor::new(SampleRate(48_000), settings()).process_stereo(&mut l, &mut r);
        assert_eq!(l, mono);
        assert_eq!(r, mono);
    }

    #[test]
    fn the_louder_channel_drives_both() {
        let mut quiet = vec![0.01_f32; 2_000];
        let mut loud = vec![0.9_f32; 2_000];
        Compressor::new(SampleRate(48_000), settings()).process_stereo(&mut quiet, &mut loud);
        let mut alone = vec![0.01_f32; 2_000];
        Compressor::new(SampleRate(48_000), settings()).process_mono(&mut alone);
        // Alone, the quiet signal is far below the threshold; next to the loud channel it is
        // turned down with it.
        assert!(quiet[1_999] < alone[1_999]);
    }

    #[test]
    fn output_is_finite_and_bounded_for_extreme_settings() {
        let extreme = CompressorSettings {
            threshold: Db(-60.0),
            ratio: 20.0,
            attack: Milliseconds(0.1),
            release: Milliseconds(10.0),
            makeup: Db(24.0),
            wet_pct: 100.0,
        };
        let mut out = noise(10_000, 9);
        Compressor::new(SampleRate(48_000), extreme).process_mono(&mut out);
        assert!(out.iter().all(|v| v.is_finite() && v.abs() < 20.0));
    }

    #[test]
    fn silence_stays_silent_and_reset_clears_the_envelope() {
        let mut c = Compressor::new(SampleRate(48_000), settings());
        let mut loud = vec![0.9_f32; 4_800];
        c.process_mono(&mut loud);
        c.reset();
        let mut silence = vec![0.0_f32; 64];
        c.process_mono(&mut silence);
        assert!(silence.iter().all(|v| *v == 0.0));
    }

    #[test]
    fn a_wet_change_ramps_instead_of_jumping() {
        let dry = CompressorSettings {
            wet_pct: 0.0,
            ..settings()
        };
        let mut c = Compressor::new(SampleRate(48_000), dry);
        c.set_settings(settings());
        let mut out = vec![0.5_f32; 480];
        c.process_mono(&mut out);
        assert!((out[1] - out[0]).abs() < 0.01, "first step too large");
    }

    #[test]
    fn works_through_the_effect_trait_for_mono_and_stereo() {
        let mut effect: Box<dyn AudioEffect> =
            Box::new(Compressor::new(SampleRate(48_000), settings()));
        assert_eq!(effect.channel_support(), ChannelSupport::Either);
        assert_eq!(effect.latency(), 0);
        let mut mono = vec![0.5_f32; 256];
        effect.process(&mut [&mut mono[..]]);
        let (mut l, mut r) = (vec![0.5_f32; 256], vec![0.5_f32; 256]);
        effect.reset();
        effect.process(&mut [&mut l[..], &mut r[..]]);
        assert_eq!(l, mono);
    }
}
```

`crates/dsp/src/compressor/settings.rs` — create it with only its `#[cfg(test)]` module:

```rust
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_inside_their_ranges() {
        let d = CompressorSettings::default();
        assert_eq!(d.clamped(), d);
    }

    #[test]
    fn out_of_range_and_nan_settings_are_clamped() {
        let wild = CompressorSettings {
            threshold: Db(f32::NAN),
            ratio: 99.0,
            attack: Milliseconds(-1.0),
            release: Milliseconds(1e9),
            makeup: Db(100.0),
            wet_pct: 250.0,
        }
        .clamped();
        assert_eq!(wild.threshold, Db(-24.0));
        assert_eq!(wild.ratio, 20.0);
        assert_eq!(wild.attack, Milliseconds(0.1));
        assert_eq!(wild.release, Milliseconds(1000.0));
        assert_eq!(wild.makeup, Db(24.0));
        assert_eq!(wild.wet_pct, 100.0);
    }

    #[test]
    fn auto_makeup_matches_the_documented_values() {
        assert!((auto_makeup(4.0).0 - 2.4988).abs() < 0.01);
        assert!((auto_makeup(2.0).0 - 6.0206).abs() < 0.01);
        assert_eq!(auto_makeup(1.0), Db(0.0));
        assert_eq!(auto_makeup(0.5), Db(0.0));
    }
}
```

- [x] **Step 2: Run to verify failure**

Run: `cargo test -p infamous-units`
Expected: FAIL to compile — `cannot find type 'Milliseconds' in this scope`.

Run: `cargo test -p infamous-dsp`
Expected: FAIL to compile — `unresolved import settings::{…}` in `compressor/mod.rs` and
`unresolved import compressor::{…}` in `lib.rs`; in the compressor test module `use super::*`
brings in nothing yet, so `cannot find type 'CompressorSettings'` and `'Compressor'`.

- [x] **Step 3: Implement**

Three edits. Insert each block exactly where stated; nothing else changes.

`crates/units/src/lib.rs` — after the `Hz` type and before `/// A duration or position in
seconds.`:

```rust
/// A duration in milliseconds (attack and release times).
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd, Default)]
pub struct Milliseconds(pub f32);

impl Milliseconds {
    /// This duration in seconds.
    pub fn to_seconds(self) -> Seconds {
        Seconds(f64::from(self.0) / 1000.0)
    }
}
```

`crates/dsp/src/compressor/settings.rs` — everything above the `#[cfg(test)]` module already in
the file:

```rust
//! Compressor settings, their ranges and the makeup-gain helper.

use infamous_units::{Db, Milliseconds};

/// Lowest threshold.
pub const THRESHOLD_MIN: Db = Db(-60.0);
/// Highest threshold.
pub const THRESHOLD_MAX: Db = Db(0.0);
/// Ratio range, `n:1`.
pub const RATIO_RANGE: (f32, f32) = (1.0, 20.0);
/// Attack time range.
pub const ATTACK_RANGE: (Milliseconds, Milliseconds) = (Milliseconds(0.1), Milliseconds(100.0));
/// Release time range.
pub const RELEASE_RANGE: (Milliseconds, Milliseconds) = (Milliseconds(10.0), Milliseconds(1000.0));
/// Makeup gain range.
pub const MAKEUP_RANGE: (Db, Db) = (Db(0.0), Db(24.0));
/// Wet range in percent.
pub const WET_RANGE: (f32, f32) = (0.0, 100.0);

/// Compressor settings; the documented ranges are enforced by [`CompressorSettings::clamped`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CompressorSettings {
    /// Level above which compression starts.
    pub threshold: Db,
    /// Compression ratio, `n:1`.
    pub ratio: f32,
    /// Envelope attack time.
    pub attack: Milliseconds,
    /// Envelope release time.
    pub release: Milliseconds,
    /// Gain applied to the compressed signal.
    pub makeup: Db,
    /// Share of the compressed signal in the output: 0 is dry, 100 is fully compressed.
    pub wet_pct: f32,
}

impl Default for CompressorSettings {
    fn default() -> Self {
        Self {
            threshold: Db(-24.0),
            ratio: 2.0,
            attack: Milliseconds(10.0),
            release: Milliseconds(100.0),
            makeup: Db(0.0),
            wet_pct: 0.0,
        }
    }
}

/// `value` limited to `[low, high]`; NaN becomes `fallback`.
fn fit(value: f32, fallback: f32, low: f32, high: f32) -> f32 {
    if value.is_nan() {
        fallback
    } else {
        value.clamp(low, high)
    }
}

impl CompressorSettings {
    /// The same settings with every value moved into its range; NaN becomes the default.
    pub fn clamped(self) -> Self {
        let d = Self::default();
        Self {
            threshold: Db(fit(
                self.threshold.0,
                d.threshold.0,
                THRESHOLD_MIN.0,
                THRESHOLD_MAX.0,
            )),
            ratio: fit(self.ratio, d.ratio, RATIO_RANGE.0, RATIO_RANGE.1),
            attack: Milliseconds(fit(
                self.attack.0,
                d.attack.0,
                ATTACK_RANGE.0.0,
                ATTACK_RANGE.1.0,
            )),
            release: Milliseconds(fit(
                self.release.0,
                d.release.0,
                RELEASE_RANGE.0.0,
                RELEASE_RANGE.1.0,
            )),
            makeup: Db(fit(
                self.makeup.0,
                d.makeup.0,
                MAKEUP_RANGE.0.0,
                MAKEUP_RANGE.1.0,
            )),
            wet_pct: fit(self.wet_pct, d.wet_pct, WET_RANGE.0, WET_RANGE.1),
        }
    }
}

/// Makeup gain that keeps the level roughly constant for `ratio`: `20·log10(ratio / (ratio − 1))`.
/// A ratio of 1 or less needs none.
pub fn auto_makeup(ratio: f32) -> Db {
    if ratio <= 1.0 {
        return Db(0.0);
    }
    Db(20.0 * (ratio / (ratio - 1.0)).log10())
}
```

`crates/dsp/src/compressor/mod.rs` — between the `pub use settings::{…};` block and
`#[cfg(test)] mod tests`:

```rust
use infamous_units::{Milliseconds, SampleRate};

use crate::effect::{AudioEffect, ChannelSupport};
use crate::ramp::Ramp;

/// Width of the soft knee on each side of the threshold (linear amplitude, as in v0.11.0).
const KNEE_WIDTH: f32 = 3.0;
/// Ramp time for the makeup gain and the wet amount.
const SMOOTHING_MS: f32 = 5.0;

/// Exponential smoothing coefficient for a time constant; 0 for a time of zero.
fn smoothing_coefficient(time: Milliseconds, rate: SampleRate) -> f32 {
    let rc = (time.0 / 1000.0) * rate.0 as f32;
    if rc <= 0.0 { 0.0 } else { (-1.0 / rc).exp() }
}

/// The compressor. One envelope follows the louder of the channels, so both get the same gain.
#[derive(Debug, Clone)]
pub struct Compressor {
    rate: SampleRate,
    settings: CompressorSettings,
    attack_coef: f32,
    release_coef: f32,
    threshold_lin: f32,
    makeup: Ramp,
    wet: Ramp,
    envelope: f32,
}

impl Compressor {
    /// A compressor at rest with `settings` already in force (no ramp).
    pub fn new(rate: SampleRate, settings: CompressorSettings) -> Self {
        let s = settings.clamped();
        Self {
            rate,
            settings: s,
            attack_coef: smoothing_coefficient(s.attack, rate),
            release_coef: smoothing_coefficient(s.release, rate),
            threshold_lin: 10.0_f32.powf(s.threshold.0 / 20.0),
            makeup: Ramp::new(10.0_f32.powf(s.makeup.0 / 20.0)),
            wet: Ramp::new(s.wet_pct / 100.0),
            envelope: 0.0,
        }
    }

    /// Settings currently in force (after clamping).
    pub fn settings(&self) -> CompressorSettings {
        self.settings
    }

    /// Changes the settings. Makeup and wet ramp over 5 ms; the rest takes effect at once.
    pub fn set_settings(&mut self, settings: CompressorSettings) {
        let s = settings.clamped();
        let frames = (SMOOTHING_MS / 1000.0 * self.rate.0 as f32) as u32;
        self.attack_coef = smoothing_coefficient(s.attack, self.rate);
        self.release_coef = smoothing_coefficient(s.release, self.rate);
        self.threshold_lin = 10.0_f32.powf(s.threshold.0 / 20.0);
        self.makeup
            .set_target(10.0_f32.powf(s.makeup.0 / 20.0), frames);
        self.wet.set_target(s.wet_pct / 100.0, frames);
        self.settings = s;
    }

    /// Linear gain for an envelope value (the v0.11.0 curve).
    fn gain(&self, envelope: f32) -> f32 {
        let ratio = self.settings.ratio;
        let threshold = self.threshold_lin;
        let exponent = if envelope >= threshold + KNEE_WIDTH {
            let db_above = 20.0 * (envelope / threshold).log10();
            ((db_above / ratio) - db_above) / 20.0
        } else if envelope >= threshold - KNEE_WIDTH {
            let t = (envelope - (threshold - KNEE_WIDTH)) / (2.0 * KNEE_WIDTH);
            let db_full = if envelope >= threshold {
                let db_above = 20.0 * (envelope / threshold).log10();
                (db_above / ratio) - db_above
            } else {
                0.0
            };
            t * db_full / 20.0
        } else {
            0.0
        };
        10.0_f32.powf(exponent)
    }

    /// Updates the envelope with `level` and returns `(gain, makeup, wet)` for this frame.
    fn advance(&mut self, level: f32) -> (f32, f32, f32) {
        let coefficient = if level > self.envelope {
            self.attack_coef
        } else {
            self.release_coef
        };
        self.envelope = self.envelope * coefficient + level * (1.0 - coefficient);
        (
            self.gain(self.envelope),
            self.makeup.next(),
            self.wet.next(),
        )
    }

    /// Compresses one mono block in place.
    pub fn process_mono(&mut self, samples: &mut [f32]) {
        for sample in samples.iter_mut() {
            let (gain, makeup, wet) = self.advance(sample.abs());
            let dry = 1.0 - wet;
            let compressed = (*sample * gain) * makeup;
            *sample = dry * *sample + wet * compressed;
        }
    }

    /// Compresses a stereo block in place with a linked detector (`max(|L|, |R|)`).
    pub fn process_stereo(&mut self, left: &mut [f32], right: &mut [f32]) {
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            let (gain, makeup, wet) = self.advance(l.abs().max(r.abs()));
            let dry = 1.0 - wet;
            *l = dry * *l + wet * ((*l * gain) * makeup);
            *r = dry * *r + wet * ((*r * gain) * makeup);
        }
    }
}

impl AudioEffect for Compressor {
    fn channel_support(&self) -> ChannelSupport {
        ChannelSupport::Either
    }

    fn reset(&mut self) {
        self.envelope = 0.0;
    }

    fn process(&mut self, channels: &mut [&mut [f32]]) {
        match channels {
            [mono] => self.process_mono(mono),
            [left, right, ..] => self.process_stereo(left, right),
            [] => {}
        }
    }
}
```

`crates/dsp/src/lib.rs` needs no further change: the `mod compressor;` declaration and the
`pub use compressor::{…}` block from Step 1 are the whole wiring, and they deliberately do not
mention `CompressorPreset` — Task 4 adds `crates/dsp/src/compressor/preset.rs` and that name.

- [x] **Step 4: Run to verify they pass**

Run: `cargo test -p infamous-units && cargo test -p infamous-dsp`
Expected: PASS — `milliseconds_convert_to_seconds`, the settings tests and the nine compressor
tests above all green.

- [x] **Step 5: Lint and commit**

Run: `cargo clippy --workspace --all-targets --all-features -- -D warnings`, then
`cargo fmt --all --check`, then `cargo xtask arch-check`.
Expected: clean.

```bash
git add crates/dsp/src/compressor crates/dsp/src/lib.rs crates/units/src/lib.rs
git commit -m "feat(dsp): port the v0.11.0 compressor into the dsp crate"
```

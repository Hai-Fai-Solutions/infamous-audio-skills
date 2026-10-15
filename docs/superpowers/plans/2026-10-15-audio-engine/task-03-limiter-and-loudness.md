# Task 3 — `dsp` true-peak measurement, safety limiter and loudness

> This is Task 3. of the audio engine plan. Tasks run test-first, in order. Global constraints, review focus and the file structure live in [`shared-constraints.md`](shared-constraints.md); the spec is [`../../specs/2026-10-15-audio-engine-design.md`](../../../specs/2026-10-15-audio-engine-design.md).

### Task 3: `dsp` true-peak measurement, safety limiter and loudness

**Files:**
- Create: `crates/dsp/src/true_peak.rs`, `crates/dsp/src/limiter.rs`, `crates/dsp/src/loudness.rs`
- Modify: `crates/dsp/src/lib.rs`, `crates/dsp/Cargo.toml`, root `Cargo.toml` (`ebur128`)

**Interfaces:**
- Consumes: `Ramp`, `DelayLine` (Task 2), `Db`, `SampleRate`.
- Produces:
  - `TruePeakDetector::new(channels: usize)`, `prime(&mut self, frame: &[f32])`,
    `push(&mut self, frame: &[f32]) -> f32` (peak around the frame pushed `TRUE_PEAK_LATENCY`
    frames ago), `reset(&mut self)`; `pub const TRUE_PEAK_LATENCY: usize = 10`.
  - `TruePeakMeter::new(channels)`, `push_planar(&mut self, &[&[f32]])`, `finish(&mut self) -> f32`;
    `true_peak(channels: &[&[f32]]) -> f32` (linear, 4× oversampled).
  - `TruePeakLimiter::new(SampleRate, channels: usize, ceiling: Db, lookahead_ms: f32, release_ms: f32)`,
    `latency(&self) -> u32`, `set_enabled(&mut self, bool)`, `reset(&mut self)`,
    `process(&mut self, &mut [&mut [f32]])`.
  - `LoudnessMeter::new(SampleRate, channels: u32) -> Result<Self, String>`,
    `push_planar(&mut self, &[&[f32]]) -> Result<(), String>`, `integrated(&self) -> Option<f64>`.
  - `FinalizeMode::{Loudness, Peak}`;
    `finalize_gain(mode, lufs: Option<f64>, true_peak: f64, target_lufs: f64, ceiling_db: f64) -> f64`.

- [x] **Step 1: Write the failing tests**

Add to `crates/dsp/src/lib.rs`: `mod true_peak; mod limiter; mod loudness;` and
`pub use true_peak::{true_peak, TruePeakDetector, TruePeakMeter, TRUE_PEAK_LATENCY};`
`pub use limiter::TruePeakLimiter;`
`pub use loudness::{finalize_gain, FinalizeMode, LoudnessMeter};`. Add
`ebur128 = "0.1"` (pinned per the Global Constraints) to the root `[workspace.dependencies]`
and `ebur128.workspace = true` to `crates/dsp/Cargo.toml`.

`true_peak.rs`:

```rust
#[cfg(test)]
mod tests {
    use super::*;

    fn sine(freq_over_rate: f64, phase: f64, amp: f64, frames: usize) -> Vec<f32> {
        (0..frames)
            .map(|n| (amp * (2.0 * std::f64::consts::PI * freq_over_rate * n as f64 + phase).sin()) as f32)
            .collect()
    }

    #[test]
    fn inter_sample_peak_is_found() {
        // fs/4 with a pi/4 phase: every sample is +-0.7071 but the waveform peaks at 1.0.
        let x = sine(0.25, std::f64::consts::FRAC_PI_4, 1.0, 4_800);
        let sample_peak = x.iter().fold(0.0_f32, |m, v| m.max(v.abs()));
        assert!((sample_peak - std::f32::consts::FRAC_1_SQRT_2).abs() < 1e-3);
        let tp = true_peak(&[&x]);
        // The waveform peaks at 1.0; the edge padding adds a start transient. scipy's
        // `resample_poly(x, 4, 1, padtype="edge")` (the v0.11.0 reference) gives 1.0433 as well.
        assert!((tp - 1.0433).abs() < 1e-3, "true peak {tp}");
    }

    #[test]
    fn silence_has_no_peak() {
        let x = vec![0.0_f32; 1_000];
        assert_eq!(true_peak(&[&x, &x]), 0.0);
    }

    #[test]
    fn meter_matches_the_one_shot_helper_across_blocks() {
        let x = sine(0.031, 0.3, 0.8, 3_000);
        let mut m = TruePeakMeter::new(1);
        m.push_planar(&[&x[..1_234]]);
        m.push_planar(&[&x[1_234..]]);
        assert!((m.finish() - true_peak(&[&x])).abs() < 1e-6);
    }
}
```

`limiter.rs`:

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use crate::true_peak::true_peak;

    fn noise(frames: usize, amp: f32, seed: u32) -> Vec<f32> {
        let mut s = seed;
        (0..frames)
            .map(|_| {
                s ^= s << 13;
                s ^= s >> 17;
                s ^= s << 5;
                (s as f32 / u32::MAX as f32 * 2.0 - 1.0) * amp
            })
            .collect()
    }

    fn run(limiter: &mut TruePeakLimiter, l: &mut [f32], r: &mut [f32]) {
        limiter.process(&mut [l, r]);
    }

    #[test]
    fn output_never_exceeds_the_ceiling() {
        let mut l = noise(24_000, 3.0, 12345);
        let mut r = noise(24_000, 3.0, 54321);
        let mut lim = TruePeakLimiter::new(SampleRate(48_000), 2, Db(-1.0), 1.0, 100.0);
        run(&mut lim, &mut l, &mut r);
        let ceiling = Db(-1.0).to_linear();
        // Skip the initial latency; allow 0.2 dB for gain variation between samples.
        let skip = lim.latency() as usize;
        let tp = true_peak(&[&l[skip..], &r[skip..]]);
        assert!(tp <= ceiling * 1.023, "true peak {tp} above {ceiling}");
    }

    #[test]
    fn quiet_signals_pass_unchanged_but_delayed() {
        let input = noise(2_000, 0.1, 7);
        let (mut l, mut r) = (input.clone(), input.clone());
        let mut lim = TruePeakLimiter::new(SampleRate(48_000), 2, Db(-1.0), 1.0, 100.0);
        let d = lim.latency() as usize;
        run(&mut lim, &mut l, &mut r);
        assert_eq!(&l[d..], &input[..input.len() - d]);
        assert_eq!(l, r);
    }

    #[test]
    fn disabled_limiter_only_delays() {
        let input = noise(4_000, 3.0, 99);
        let (mut l, mut r) = (input.clone(), input.clone());
        let mut lim = TruePeakLimiter::new(SampleRate(48_000), 2, Db(-1.0), 1.0, 100.0);
        lim.set_enabled(false);
        let d = lim.latency() as usize;
        // The enable ramp (5 ms = 240 frames) must finish before the comparison window.
        run(&mut lim, &mut l, &mut r);
        let from = d + 1_000;
        assert_eq!(&l[from..], &input[from - d..input.len() - d]);
    }

    #[test]
    fn silence_stays_silent() {
        let (mut l, mut r) = (vec![0.0_f32; 1_000], vec![0.0_f32; 1_000]);
        let mut lim = TruePeakLimiter::new(SampleRate(44_100), 2, Db(-1.0), 1.0, 100.0);
        run(&mut lim, &mut l, &mut r);
        assert!(l.iter().chain(r.iter()).all(|v| *v == 0.0));
    }

    #[test]
    fn block_size_does_not_change_the_output() {
        let input = noise(3_000, 2.0, 4242);
        let render = |block: usize| {
            let mut out = input.clone();
            let mut lim = TruePeakLimiter::new(SampleRate(48_000), 1, Db(-3.0), 1.0, 50.0);
            for chunk in out.chunks_mut(block) {
                lim.process(&mut [chunk]);
            }
            out
        };
        assert_eq!(render(64), render(1_000));
        assert_eq!(render(64), render(3_000));
    }
}
```

`loudness.rs`:

```rust
#[cfg(test)]
mod tests {
    use super::*;

    fn tone(amp: f32, frames: usize) -> Vec<f32> {
        (0..frames)
            .map(|n| amp * (2.0 * std::f32::consts::PI * 997.0 * n as f32 / 48_000.0).sin())
            .collect()
    }

    #[test]
    fn a_stereo_tone_measures_close_to_its_level() {
        let x = tone(0.1, 96_000);
        let mut m = LoudnessMeter::new(SampleRate(48_000), 2).unwrap();
        m.push_planar(&[&x, &x]).unwrap();
        let lufs = m.integrated().unwrap();
        assert!((lufs + 20.0).abs() < 0.15, "lufs {lufs}");
    }

    #[test]
    fn digital_silence_has_no_loudness() {
        let x = vec![0.0_f32; 96_000];
        let mut m = LoudnessMeter::new(SampleRate(48_000), 2).unwrap();
        m.push_planar(&[&x, &x]).unwrap();
        assert_eq!(m.integrated(), None);
    }

    #[test]
    fn loudness_mode_gains_to_the_target() {
        let g = finalize_gain(FinalizeMode::Loudness, Some(-30.0), 0.01, -23.0, -1.0);
        assert!((g - 10.0_f64.powf(7.0 / 20.0)).abs() < 1e-9);
    }

    #[test]
    fn the_ceiling_clamps_after_the_loudness_gain() {
        // +7 dB would put a 0.8 peak (-1.94 dBFS) at +5.06 dBFS; the ceiling pulls it back.
        let g = finalize_gain(FinalizeMode::Loudness, Some(-30.0), 0.8, -23.0, -1.0);
        let final_peak_db = 20.0 * (0.8 * g).log10();
        assert!((final_peak_db + 1.0).abs() < 1e-9);
    }

    #[test]
    fn peak_mode_never_boosts() {
        assert_eq!(finalize_gain(FinalizeMode::Peak, Some(-40.0), 0.1, -23.0, -1.0), 1.0);
        let g = finalize_gain(FinalizeMode::Peak, None, 2.0, -23.0, -1.0);
        assert!((20.0 * (2.0 * g).log10() + 1.0).abs() < 1e-9);
    }

    #[test]
    fn unmeasurable_loudness_skips_the_gain_step_only() {
        assert_eq!(finalize_gain(FinalizeMode::Loudness, None, 0.5, -23.0, -1.0), 1.0);
        assert_eq!(finalize_gain(FinalizeMode::Loudness, None, 0.0, -23.0, -1.0), 1.0);
    }
}
```

- [x] **Step 2: Run to verify failure**

Run: `cargo test -p infamous-dsp`
Expected: FAIL to compile.

- [x] **Step 3: Implement**

`true_peak.rs`:

```rust
//! True-peak (inter-sample peak) measurement with 4× oversampling.
//!
//! The interpolation filter is the Kaiser-windowed sinc (β = 5, 81 taps) that `scipy`'s
//! `resample_poly(x, 4, 1)` uses, so results agree with the v0.11.0 reference.

use std::f64::consts::PI;

const UP: usize = 4;
const HALF: usize = 40;
const TAPS: usize = 2 * HALF + 1;
const PHASE_TAPS: usize = TAPS.div_ceil(UP);

/// Frames between a pushed frame and the instant the detector's estimate refers to.
pub const TRUE_PEAK_LATENCY: usize = HALF / UP;

fn bessel_i0(x: f64) -> f64 {
    let mut sum = 1.0;
    let mut term = 1.0;
    let q = x * x / 4.0;
    for k in 1..64 {
        term *= q / (f64::from(k) * f64::from(k));
        sum += term;
        if term < 1e-18 * sum {
            break;
        }
    }
    sum
}

fn design() -> [[f32; PHASE_TAPS]; UP] {
    let beta = 5.0;
    let norm = bessel_i0(beta);
    let mut h = [0.0_f64; TAPS];
    for (n, tap) in h.iter_mut().enumerate() {
        let m = n as f64 - HALF as f64;
        let sinc = if m == 0.0 { 1.0 } else { (PI * m / UP as f64).sin() / (PI * m / UP as f64) };
        let r = m / HALF as f64;
        *tap = sinc * bessel_i0(beta * (1.0 - r * r).max(0.0).sqrt()) / norm;
    }
    let scale = UP as f64 / h.iter().sum::<f64>();
    let mut phases = [[0.0_f32; PHASE_TAPS]; UP];
    for (p, phase) in phases.iter_mut().enumerate() {
        for (k, tap) in phase.iter_mut().enumerate() {
            let index = UP * k + p;
            if index < TAPS {
                *tap = (h[index] * scale) as f32;
            }
        }
    }
    phases
}

/// Streaming 4× oversampled peak detector for up to a few channels.
#[derive(Debug, Clone)]
pub struct TruePeakDetector {
    phases: [[f32; PHASE_TAPS]; UP],
    history: Vec<[f32; PHASE_TAPS]>,
}

impl TruePeakDetector {
    /// A detector for `channels` channels, history cleared.
    pub fn new(channels: usize) -> Self {
        Self { phases: design(), history: vec![[0.0; PHASE_TAPS]; channels] }
    }

    /// Fills the history with `frame` (edge padding, as `padtype="edge"` does).
    pub fn prime(&mut self, frame: &[f32]) {
        for (hist, sample) in self.history.iter_mut().zip(frame) {
            *hist = [*sample; PHASE_TAPS];
        }
    }

    /// Clears the history to silence.
    pub fn reset(&mut self) {
        self.history.fill([0.0; PHASE_TAPS]);
    }

    /// Pushes one frame; returns the largest absolute oversampled value in the interval that
    /// starts [`TRUE_PEAK_LATENCY`] frames before the pushed frame.
    pub fn push(&mut self, frame: &[f32]) -> f32 {
        let mut peak = 0.0_f32;
        for (hist, sample) in self.history.iter_mut().zip(frame) {
            hist.rotate_right(1);
            hist[0] = *sample;
            for phase in &self.phases {
                let y: f32 = phase.iter().zip(hist.iter()).map(|(h, x)| h * x).sum();
                peak = peak.max(y.abs());
            }
        }
        peak
    }
}

/// Accumulates the true peak of a whole signal delivered in planar blocks.
#[derive(Debug, Clone)]
pub struct TruePeakMeter {
    detector: TruePeakDetector,
    peak: f32,
    last: Vec<f32>,
    started: bool,
}

impl TruePeakMeter {
    /// A meter for `channels` channels.
    pub fn new(channels: usize) -> Self {
        Self { detector: TruePeakDetector::new(channels), peak: 0.0, last: vec![0.0; channels], started: false }
    }

    /// Adds a planar block (one slice per channel, equal lengths).
    pub fn push_planar(&mut self, channels: &[&[f32]]) {
        let frames = channels.first().map_or(0, |c| c.len());
        for i in 0..frames {
            for (c, channel) in channels.iter().enumerate() {
                self.last[c] = channel[i];
            }
            if !self.started {
                self.detector.prime(&self.last);
                self.started = true;
            }
            self.peak = self.peak.max(self.detector.push(&self.last));
        }
    }

    /// Flushes the filter tail and returns the linear true peak.
    pub fn finish(&mut self) -> f32 {
        if self.started {
            for _ in 0..TRUE_PEAK_LATENCY {
                self.peak = self.peak.max(self.detector.push(&self.last));
            }
        }
        self.peak
    }
}

/// Linear true peak of planar channels (0.0 for empty input).
pub fn true_peak(channels: &[&[f32]]) -> f32 {
    let mut meter = TruePeakMeter::new(channels.len());
    meter.push_planar(channels);
    meter.finish()
}
```

`limiter.rs`:

```rust
//! A transparent look-ahead true-peak limiter used as the master safety stage.
//!
//! Per frame: the true-peak estimate gives the gain `needed` to stay under the ceiling; a sliding
//! minimum over the look-ahead window and a moving average over the same window turn that into a
//! smooth attack that is provably ≤ `needed` for every sample; a one-pole release slews the gain
//! back up. The audio is delayed by the same look-ahead, so the gain meets the audio it was
//! computed for. Disabling ramps the gain reduction away but keeps the delay constant.

use infamous_units::{Db, SampleRate};

use crate::delay::DelayLine;
use crate::ramp::Ramp;
use crate::true_peak::{TruePeakDetector, TRUE_PEAK_LATENCY};

const ENABLE_RAMP_MS: f32 = 5.0;

/// Look-ahead true-peak limiter for up to two linked channels.
#[derive(Debug, Clone)]
pub struct TruePeakLimiter {
    channels: usize,
    ceiling: f32,
    look: usize,
    release_coef: f32,
    detector: TruePeakDetector,
    audio: Vec<DelayLine>,
    needed: Vec<f32>,
    needed_pos: usize,
    mins: Vec<f32>,
    mins_pos: usize,
    mins_sum: f64,
    gain_prev: f32,
    depth: Ramp,
    ramp_frames: u32,
}

impl TruePeakLimiter {
    /// A limiter with the given ceiling, look-ahead and release time.
    pub fn new(rate: SampleRate, channels: usize, ceiling: Db, lookahead_ms: f32, release_ms: f32) -> Self {
        let sr = rate.0 as f32;
        let look = ((lookahead_ms * sr / 1_000.0).round() as usize).max(1);
        let release_frames = (release_ms * sr / 1_000.0).max(1.0);
        Self {
            channels: channels.clamp(1, 2),
            ceiling: ceiling.to_linear(),
            look,
            release_coef: 1.0 - (-1.0 / release_frames).exp(),
            detector: TruePeakDetector::new(channels.clamp(1, 2)),
            audio: (0..channels.clamp(1, 2)).map(|_| DelayLine::new(look + TRUE_PEAK_LATENCY - 1)).collect(),
            needed: vec![1.0; look],
            needed_pos: 0,
            mins: vec![1.0; look],
            mins_pos: 0,
            mins_sum: look as f64,
            gain_prev: 1.0,
            depth: Ramp::new(1.0),
            ramp_frames: (ENABLE_RAMP_MS * sr / 1_000.0).round() as u32,
        }
    }

    /// Delay in frames that the limiter adds (constant, also when disabled).
    pub fn latency(&self) -> u32 {
        (self.look + TRUE_PEAK_LATENCY - 1) as u32
    }

    /// Ramps the gain reduction in (true) or out (false) over about 5 ms.
    pub fn set_enabled(&mut self, enabled: bool) {
        self.depth.set_target(if enabled { 1.0 } else { 0.0 }, self.ramp_frames);
    }

    /// Clears all internal state.
    pub fn reset(&mut self) {
        self.detector.reset();
        for line in &mut self.audio {
            line.reset();
        }
        self.needed.fill(1.0);
        self.mins.fill(1.0);
        self.mins_sum = self.look as f64;
        self.gain_prev = 1.0;
    }

    /// Limits a block in place (channel slices have equal length).
    #[allow(clippy::needless_range_loop)] // frame-major loop over planar channels
    pub fn process(&mut self, channels: &mut [&mut [f32]]) {
        let frames = channels.first().map_or(0, |c| c.len());
        let n = self.channels.min(channels.len());
        for i in 0..frames {
            let mut frame = [0.0_f32; 2];
            for c in 0..n {
                frame[c] = channels[c][i];
            }
            let estimate = self.detector.push(&frame[..n]);
            let need = if estimate > self.ceiling { self.ceiling / estimate } else { 1.0 };
            self.needed[self.needed_pos] = need;
            self.needed_pos = (self.needed_pos + 1) % self.look;
            let minimum = self.needed.iter().copied().fold(1.0_f32, f32::min);

            self.mins_sum += f64::from(minimum) - f64::from(self.mins[self.mins_pos]);
            self.mins[self.mins_pos] = minimum;
            self.mins_pos = (self.mins_pos + 1) % self.look;
            let average = (self.mins_sum / self.look as f64) as f32;

            let released = self.gain_prev + (1.0 - self.gain_prev) * self.release_coef;
            let gain = average.min(released).min(1.0);
            self.gain_prev = gain;

            let effective = 1.0 + self.depth.next() * (gain - 1.0);
            for c in 0..n {
                channels[c][i] = self.audio[c].process_sample(channels[c][i]) * effective;
            }
        }
    }
}
```

`loudness.rs`:

```rust
//! Integrated loudness (ITU-R BS.1770-4 / EBU R128) and the export finalise gain.

use ebur128::{EbuR128, Mode};
use infamous_units::SampleRate;

/// Streaming integrated-loudness meter.
pub struct LoudnessMeter {
    inner: EbuR128,
}

impl LoudnessMeter {
    /// A meter for `channels` channels at `rate`.
    pub fn new(rate: SampleRate, channels: u32) -> Result<Self, String> {
        EbuR128::new(channels, rate.0, Mode::I)
            .map(|inner| Self { inner })
            .map_err(|e| e.to_string())
    }

    /// Adds a planar block.
    pub fn push_planar(&mut self, channels: &[&[f32]]) -> Result<(), String> {
        self.inner.add_frames_planar_f32(channels).map_err(|e| e.to_string())
    }

    /// Gated integrated loudness in LUFS, or `None` when nothing is loud enough to measure.
    pub fn integrated(&self) -> Option<f64> {
        self.inner.loudness_global().ok().filter(|v| v.is_finite())
    }
}

/// How an export is finalised (setting `mix_render_mode`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FinalizeMode {
    /// Gain to the loudness target, then down-only to the true-peak ceiling.
    Loudness,
    /// Down-only to the true-peak ceiling.
    Peak,
}

/// The single static gain that finalises a mix, as v0.11.0's `finalize_mix_bus` did.
///
/// `true_peak` is the linear true peak of the un-gained mix; `ceiling_db` the true-peak ceiling.
pub fn finalize_gain(mode: FinalizeMode, lufs: Option<f64>, true_peak: f64, target_lufs: f64, ceiling_db: f64) -> f64 {
    let mut gain = 1.0;
    if mode == FinalizeMode::Loudness
        && let Some(measured) = lufs
    {
        gain = 10.0_f64.powf((target_lufs - measured) / 20.0);
    }
    let peak = true_peak * gain;
    if peak > 0.0 {
        let peak_db = 20.0 * peak.log10();
        if peak_db > ceiling_db {
            gain *= 10.0_f64.powf((ceiling_db - peak_db) / 20.0);
        }
    }
    gain
}
```

- [x] **Step 4: Run to verify they pass**

Run: `cargo test -p infamous-dsp`
Expected: PASS. If `output_never_exceeds_the_ceiling` fails by a hair, print the measured true
peak: a failure above `ceiling × 1.04` means a bug in the min/average windowing (re-check that
`needed`, `mins` and the audio delay use the same `look`); a failure inside that band is a
tolerance question and must be reported, not silently widened.

- [x] **Step 5: Lint, licence check and commit**

Run: `cargo clippy --workspace --all-targets --all-features -- -D warnings && cargo fmt --all --check && cargo xtask arch-check && cargo deny check`
Expected: clean (stop and report if `ebur128` brings a licence that is not allowed).

```bash
git add Cargo.toml Cargo.lock crates/dsp
git commit -m "feat(dsp): add true-peak measurement, safety limiter and loudness"
```

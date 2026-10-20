# Task 4 — `mir`: tempo estimate

> Task 4 of the tempo analysis plan. Read [`shared-constraints.md`](shared-constraints.md) first.
>
> **Depends on:** 3 · **Can run in parallel with:** 9 · **Shared files:** **M**

librosa 0.11.0's `feature.tempo(onset_envelope=env, sr, hop_length=256)` with its defaults
(`start_bpm=120`, `std_bpm=1.0`, `ac_size=8.0`, `max_tempo=320`, `aggregate=np.mean`). Facts to port
(verify against `librosa/feature/rhythm.py` and `librosa/feature/spectral.py::tempogram` of 0.11.0;
the goldens win):

1. `win_length = round(ac_size · sr / hop)` (`time_to_frames`) — **1 500 frames at 48 kHz** (the
   spec's "384" is the tempogram's own default, which `feature.tempo` does not use; this task
   corrects it).
2. **Autocorrelation tempogram:** the envelope padded by `win_length / 2` on both sides with
   `mode="linear_ramp", end_values=0` (a ramp from 0 to the edge value); one window of `win_length`
   per envelope frame (hop 1); each window × periodic Hann of `win_length`; autocorrelation of each
   window up to lag `win_length − 1` (FFT of size ≥ 2·win_length, `|X|²`, inverse); each frame
   normalised by its maximum (`norm=np.inf`; an all-zero frame stays zero).
3. `tg = mean over frames` → one value per lag.
4. `bpms[lag] = 60 · sr / (hop · lag)` (lag 0 → ∞).
5. `logprior = −0.5 · ((log2(bpms) − log2(start_bpm)) / std_bpm)²`; `logprior[bpms > max_tempo] = −∞`.
6. `best = argmax(log1p(1e6 · tg) + logprior)`; the estimate is `bpms[best]`.

Memory and time: one window buffer and the running `tg` sum (`win_length` values); the FFT plan is
made once. A 3-hour envelope is ≈2 M windows: about a minute in the background job — report
progress every 1 000 windows.

**Files:**
- Create: `crates/mir/src/beats/tempo.rs`
- Create: `crates/mir/tests/tempo_goldens.rs`
- Modify: `crates/mir/src/beats/mod.rs` (`pub use tempo::{estimate_tempo, TempoPrior};`)

**Interfaces:**
- Consumes: Task 3 (`Progress`, `Stage::Tempo`, `Cancelled`, `HOP`).
- Produces:
  - `pub struct TempoPrior { pub start_bpm: f64, pub std_bpm: f64, pub max_tempo: f64 }` with `Default` = 120, 1.0, 320
  - `pub fn estimate_tempo(envelope: &[f32], sample_rate: u32, prior: TempoPrior, progress: Progress<'_>) -> Result<f64, Cancelled>`
    — `0.0` when the envelope is all zero (no tempo)

- [ ] **Step 1: Write the failing tests**

`crates/mir/tests/tempo_goldens.rs`:

```rust
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use common::*;
use infamous_mir::beats::{SliceSource, TempoPrior, estimate_tempo, onset_envelope};

fn estimate(y: &[f32], rate: u32) -> f64 {
    let env = onset_envelope(&mut SliceSource::new(y), rate, &mut |_, _| true).unwrap();
    estimate_tempo(&env, rate, TempoPrior::default(), &mut |_, _| true).unwrap()
}

#[test]
fn every_estimate_matches_librosa_within_half_a_percent() {
    for clip in CLIPS {
        if !has(&format!("{clip}.wav")) { continue; }
        let (rate, y) = read_wav(&format!("{clip}.wav"));
        let golden = golden(&format!("{clip}.golden.json"))["estimate"].as_f64().unwrap();
        let got = estimate(&y, rate);
        assert!((got - golden).abs() <= 0.005 * golden, "{clip}: {got} vs {golden}");
    }
}

/// A click every `60 / bpm` seconds, 20 s long.
fn clicks(bpm: f64) -> Vec<f32> {
    let mut y = vec![0.0_f32; 48_000 * 20];
    let mut t = 0.25;
    while t < 19.9 {
        let n = (t * 48_000.0) as usize;
        for k in 0..480 {
            let w = 0.5 - 0.5 * (2.0 * std::f64::consts::PI * k as f64 / 480.0).cos();
            y[n + k] += (0.8 * w * (2.0 * std::f64::consts::PI * 1_500.0 * k as f64 / 48_000.0).sin()) as f32;
        }
        t += 60.0 / bpm;
    }
    y
}

#[test]
fn synthetic_clicks_are_found_near_their_tempo() {
    for bpm in [90.0, 120.0, 150.0] {
        let got = estimate(&clicks(bpm), 48_000);
        assert!((got - bpm).abs() <= 0.02 * bpm, "{bpm}: {got}");
    }
}

#[test]
fn silence_has_no_tempo() {
    assert_eq!(estimate(&vec![0.0; 48_000 * 5], 48_000), 0.0);
}

#[test]
fn the_prior_pulls_toward_its_start_bpm() {
    let env = onset_envelope(&mut SliceSource::new(&clicks(120.0)), 48_000, &mut |_, _| true).unwrap();
    let slow = TempoPrior { start_bpm: 60.0, ..TempoPrior::default() };
    let got = estimate_tempo(&env, 48_000, slow, &mut |_, _| true).unwrap();
    assert!((got - 60.0).abs() < 3.0 || (got - 120.0).abs() < 3.0, "an octave of the clicks: {got}");
}
```

- [ ] **Step 2: Run the tests to see them fail**

Run: `cargo test -p infamous-mir --test tempo_goldens`
Expected: FAIL to compile — `estimate_tempo`, `TempoPrior` not found.

- [ ] **Step 3: Implement**

```rust
use std::sync::Arc;

use rustfft::num_complex::Complex32;
use rustfft::{Fft, FftPlanner};

use super::HOP;
use super::progress::{Cancelled, Progress, REPORT_EVERY, Stage};

/// The prior of librosa's tempo estimate.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TempoPrior {
    /// The centre of the log-normal prior in BPM.
    pub start_bpm: f64,
    /// Its width in octaves.
    pub std_bpm: f64,
    /// Tempi above this are not considered.
    pub max_tempo: f64,
}

impl Default for TempoPrior {
    fn default() -> Self {
        Self { start_bpm: 120.0, std_bpm: 1.0, max_tempo: 320.0 }
    }
}

/// The autocorrelation window of `feature.tempo`: 8 seconds of envelope frames.
fn win_length(sample_rate: u32) -> usize {
    ((8.0 * f64::from(sample_rate) / HOP as f64).round() as usize).max(2)
}

/// librosa's single global tempo estimate; 0 when the envelope is silent.
pub fn estimate_tempo(envelope: &[f32], sample_rate: u32, prior: TempoPrior, progress: Progress<'_>) -> Result<f64, Cancelled> {
    let win = win_length(sample_rate);
    let half = win / 2;
    // linear_ramp padding to zero at both ends.
    let first = envelope.first().copied().unwrap_or(0.0);
    let last = envelope.last().copied().unwrap_or(0.0);
    let padded_at = |i: usize| -> f32 {
        if i < half {
            first * i as f32 / half as f32
        } else if i - half < envelope.len() {
            envelope[i - half]
        } else {
            let k = i - half - envelope.len();
            last * (1.0 - (k + 1) as f32 / half as f32).max(0.0)
        }
    };
    let window: Vec<f32> = (0..win)
        .map(|n| (0.5 - 0.5 * (2.0 * std::f64::consts::PI * n as f64 / win as f64).cos()) as f32)
        .collect();
    let size = (2 * win).next_power_of_two();
    let mut planner = FftPlanner::new();
    let forward: Arc<dyn Fft<f32>> = planner.plan_fft_forward(size);
    let inverse: Arc<dyn Fft<f32>> = planner.plan_fft_inverse(size);
    let mut buffer = vec![Complex32::default(); size];
    let mut sum = vec![0.0_f64; win];
    let frames = envelope.len();
    for t in 0..frames {
        if t % REPORT_EVERY == 0 && !progress(Stage::Tempo, t as f32 / frames.max(1) as f32) {
            return Err(Cancelled);
        }
        for (n, slot) in buffer.iter_mut().enumerate() {
            *slot = if n < win { Complex32::new(padded_at(t + n) * window[n], 0.0) } else { Complex32::default() };
        }
        forward.process(&mut buffer);
        for c in buffer.iter_mut() {
            *c = Complex32::new(c.norm_sqr(), 0.0);
        }
        inverse.process(&mut buffer);
        let peak = buffer[..win].iter().map(|c| c.re.abs()).fold(0.0_f32, f32::max);
        if peak > f32::MIN_POSITIVE {
            for (s, c) in sum.iter_mut().zip(&buffer[..win]) {
                *s += f64::from(c.re / peak);
            }
        }
    }
    if !progress(Stage::Tempo, 1.0) {
        return Err(Cancelled);
    }
    if sum.iter().all(|s| *s == 0.0) {
        return Ok(0.0);
    }
    let mut best = (f64::NEG_INFINITY, 0.0);
    for (lag, s) in sum.iter().enumerate().skip(1) {
        let bpm = 60.0 * f64::from(sample_rate) / (HOP as f64 * lag as f64);
        if bpm > prior.max_tempo { continue; }
        let tg = s / frames as f64;
        let logprior = -0.5 * ((bpm.log2() - prior.start_bpm.log2()) / prior.std_bpm).powi(2);
        let score = (1e6 * tg).ln_1p() + logprior;
        if score > best.0 { best = (score, bpm); }
    }
    Ok(best.1)
}
```

The normalisation divides by the window's own maximum; librosa's `util.normalize(norm=np.inf,
threshold=None)` leaves a zero frame at zero — the `peak > MIN_POSITIVE` guard does the same.
`rustfft`'s inverse is unnormalised; the per-frame normalisation removes the scale, so no `1/size`
is needed. If the golden test fails by exactly one lag, check the padding (`win_length // 2` both
sides) and the frame count of `librosa.util.frame` (it may produce `len(env)` frames: one per
original frame — keep `frames = envelope.len()`).

- [ ] **Step 4: Run the tests**

Run: `cargo test -p infamous-mir --release --test tempo_goldens` (release: the tempogram is slow
in debug), then `cargo test -p infamous-mir`.
Expected: PASS.

- [ ] **Step 5: Gate and commit**

```sh
mise run rs-check
git add crates/mir
git commit -m "feat(mir): librosa's global tempo estimate from an autocorrelation tempogram and a log-normal prior"
```

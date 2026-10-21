# Task 2 — `mir`: STFT, mel filter bank, power to dB

> Task 2 of the tempo analysis plan. Read [`shared-constraints.md`](shared-constraints.md) first.
>
> **Depends on:** 1 · **Can run in parallel with:** 7, 13 · **Shared files:** **M**, root `Cargo.toml`

The spectral front end of librosa's `onset_strength`, frame by frame, so a 3-hour input never
needs its whole spectrogram in memory (Task 3 streams over it).

librosa 0.11.0 facts (verify each against the fixtures; the fixture wins):
- `stft(y, n_fft=2048, hop_length=256)`: periodic Hann window of 2048, `center=True` with
  **`pad_mode="constant"`** (zeros — the default since librosa 0.10; the spec's "reflect" is
  corrected by this task), so `n_frames = 1 + len(y) / 256` (integer division) and frame *t* covers
  samples `t·256 − 1024 … t·256 + 1023` (outside the signal: 0).
- `melspectrogram`: power spectrum `|X|²` (1025 bins), `mel_basis @ S`.
- `filters.mel(sr, n_fft=2048, n_mels=128)`: Slaney scale (`htk=False`), `fmin=0`, `fmax=sr/2`,
  `norm="slaney"`.
- `power_to_db(S, ref=np.max, amin=1e-10, top_db=80)`: `10·log10(max(amin, S)) − 10·log10(max(amin, ref))`,
  then clipped below at `max − 80`.

**Files:**
- Create: `crates/mir/src/beats/mod.rs`, `crates/mir/src/beats/source.rs`, `crates/mir/src/beats/stft.rs`, `crates/mir/src/beats/mel.rs`
- Create: `crates/mir/tests/front_end_goldens.rs`
- Modify: `crates/mir/src/lib.rs` (`pub mod beats;`), `crates/mir/Cargo.toml`
  (`rustfft.workspace = true`; dev: `serde_json.workspace = true`), root `Cargo.toml`
  (`rustfft = "6"` in `[workspace.dependencies]`)

**Interfaces:**
- Produces (`infamous_mir::beats`):
  - `pub const N_FFT: usize = 2048`, `pub const HOP: usize = 256`, `pub const N_MELS: usize = 128`
  - `pub trait SampleSource { fn len(&self) -> usize; fn read(&mut self, start: usize, out: &mut [f32]); }`
    — fills `out` with the samples from `start`, zeros past the end; a source that fails reads zeros
    and remembers the failure itself (the adapter of Task 11 then cancels through the progress
    callback and reports its error), so `mir` needs no I/O error type
  - `SliceSource<'a>` — `SliceSource::new(&'a [f32])`, the `SampleSource` of a slice (tests, short inputs)
  - `Stft::new() -> Stft` (owns the window, the FFT plan and scratch buffers);
    `Stft::frame_count(len: usize) -> usize`; `Stft::power(&mut self, y: &mut dyn SampleSource, frame: usize, out: &mut [f32; 1025])`
  - `MelBank::slaney(sample_rate: u32) -> MelBank`; `MelBank::apply(&self, power: &[f32; 1025], out: &mut [f32; N_MELS])`;
    `MelBank::weights(&self) -> &[f32]` (row-major 128 × 1025, for the test)
  - `pub fn power_to_db(value: f32, reference: f32) -> f32` (without the top-dB clip; Task 3 clips with the global maximum)
  - `pub const TOP_DB: f32 = 80.0`, `pub const AMIN: f32 = 1e-10`

- [ ] **Step 1: Write the failing tests**

`crates/mir/tests/front_end_goldens.rs`:

```rust
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::path::Path;

use infamous_mir::beats::{MelBank, N_MELS, SliceSource, Stft, power_to_db};

fn fixture(name: &str) -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(name)
}

#[test]
fn the_mel_bank_matches_librosa() {
    let bytes = std::fs::read(fixture("mel_48000.bin")).unwrap();
    let golden: Vec<f32> = bytes.chunks_exact(4).map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect();
    let bank = MelBank::slaney(48_000);
    assert_eq!(bank.weights().len(), N_MELS * 1025);
    let worst = golden.iter().zip(bank.weights()).map(|(g, w)| (g - w).abs()).fold(0.0_f32, f32::max);
    let scale = golden.iter().copied().fold(0.0_f32, f32::max);
    assert!(worst <= 1e-5 * scale, "worst {worst}, scale {scale}");
}

#[test]
fn the_power_spectrum_matches_librosa_including_the_zero_padded_first_frames() {
    let json: serde_json::Value = serde_json::from_slice(&std::fs::read(fixture("stft_sine.json")).unwrap()).unwrap();
    let y: Vec<f32> = (0..9_600).map(|n| 0.5 * (2.0 * std::f32::consts::PI * 1_000.0 * n as f32 / 48_000.0).sin()).collect();
    let mut stft = Stft::new();
    let mut out = [0.0_f32; 1025];
    let mut source = SliceSource::new(&y);
    for frame in 0..4 {
        stft.power(&mut source, frame, &mut out);
        let golden: Vec<f32> = json["power"][frame].as_array().unwrap().iter().map(|v| v.as_f64().unwrap() as f32).collect();
        let peak = golden.iter().copied().fold(0.0_f32, f32::max);
        for (bin, (g, o)) in golden.iter().zip(out.iter()).enumerate() {
            assert!((g - o).abs() <= 1e-3 * peak, "frame {frame} bin {bin}: {g} vs {o}");
        }
    }
}

#[test]
fn the_frame_count_follows_centred_framing() {
    assert_eq!(Stft::frame_count(0), 1);
    assert_eq!(Stft::frame_count(255), 1);
    assert_eq!(Stft::frame_count(256), 2);
    assert_eq!(Stft::frame_count(48_000 * 24), 1 + 48_000 * 24 / 256);
}

#[test]
fn power_to_db_is_relative_to_the_reference_and_floored_at_amin() {
    assert!((power_to_db(1.0, 1.0)).abs() < 1e-6);
    assert!((power_to_db(0.01, 1.0) + 20.0).abs() < 1e-4);
    assert!((power_to_db(0.0, 1.0) + 100.0).abs() < 1e-3, "amin = 1e-10 is −100 dB");
}

#[test]
fn a_mel_frame_of_silence_is_zero() {
    let bank = MelBank::slaney(48_000);
    let mut mel = [1.0_f32; N_MELS];
    bank.apply(&[0.0; 1025], &mut mel);
    assert!(mel.iter().all(|m| *m == 0.0));
}
```

- [ ] **Step 2: Run the tests to see them fail**

Run: `cargo test -p infamous-mir --test front_end_goldens`
Expected: FAIL to compile — `infamous_mir::beats` does not exist.

- [ ] **Step 3: Implement**

`beats/mod.rs`:

```rust
//! Beat tracking: a port of librosa 0.11.0's onset strength, tempo estimate and beat tracker
//! (spec section 4). Pure and deterministic.

mod mel;
mod source;
mod stft;

pub use mel::{AMIN, MelBank, TOP_DB, power_to_db};
pub use source::{SampleSource, SliceSource};
pub use stft::{HOP, N_FFT, Stft};

/// Mel bands of the onset envelope.
pub const N_MELS: usize = 128;
```

`beats/stft.rs`:

```rust
use std::sync::Arc;

use rustfft::num_complex::Complex32;
use rustfft::{Fft, FftPlanner};

use super::SampleSource;

/// FFT size.
pub const N_FFT: usize = 2048;
/// Hop between frames.
pub const HOP: usize = 256;
/// Bins of a real spectrum of `N_FFT`.
const BINS: usize = N_FFT / 2 + 1;

/// Centred, zero-padded short-time power spectra with a periodic Hann window.
pub struct Stft {
    window: Vec<f32>,
    fft: Arc<dyn Fft<f32>>,
    buffer: Vec<Complex32>,
    scratch: Vec<Complex32>,
    samples: Vec<f32>,
}

impl Stft {
    /// A transform with its plan and buffers.
    pub fn new() -> Self {
        let window = (0..N_FFT)
            .map(|n| 0.5 - 0.5 * (2.0 * std::f64::consts::PI * n as f64 / N_FFT as f64).cos())
            .map(|w| w as f32)
            .collect();
        let fft = FftPlanner::new().plan_fft_forward(N_FFT);
        let scratch = vec![Complex32::default(); fft.get_inplace_scratch_len()];
        Self { window, fft, buffer: vec![Complex32::default(); N_FFT], scratch, samples: vec![0.0; N_FFT] }
    }

    /// Frames of a signal of `len` samples.
    pub fn frame_count(len: usize) -> usize {
        1 + len / HOP
    }

    /// The power spectrum of `frame` (centred: it starts `N_FFT / 2` samples before `frame · HOP`).
    pub fn power(&mut self, y: &mut dyn SampleSource, frame: usize, out: &mut [f32; BINS]) {
        let start = (frame * HOP) as isize - (N_FFT / 2) as isize;
        // The part before sample 0 is zero padding; the source zero-fills past its end.
        let lead = (-start).max(0) as usize;
        self.samples[..lead].fill(0.0);
        y.read(start.max(0) as usize, &mut self.samples[lead..]);
        for (n, slot) in self.buffer.iter_mut().enumerate() {
            *slot = Complex32::new(self.samples[n] * self.window[n], 0.0);
        }
        self.fft.process_with_scratch(&mut self.buffer, &mut self.scratch);
        for (o, c) in out.iter_mut().zip(&self.buffer) {
            *o = c.norm_sqr();
        }
    }
}

impl Default for Stft {
    fn default() -> Self {
        Self::new()
    }
}
```

(`BINS` is `pub(crate)` so `mel.rs` can use it; the public signatures spell it `1025`.)

`beats/source.rs`:

```rust
/// Mono samples the analysis reads by position; zeros past the end.
///
/// A source backed by files cannot fail here: it reads zeros, remembers the failure, and its
/// owner cancels the analysis through the progress callback and reports the error.
pub trait SampleSource {
    /// Samples in the source.
    fn len(&self) -> usize;
    /// Fills `out` from `start`; past the end with zeros.
    fn read(&mut self, start: usize, out: &mut [f32]);
}

/// The source of a slice in memory.
pub struct SliceSource<'a>(&'a [f32]);

impl<'a> SliceSource<'a> {
    /// A source over `samples`.
    pub fn new(samples: &'a [f32]) -> Self {
        Self(samples)
    }
}

impl SampleSource for SliceSource<'_> {
    fn len(&self) -> usize {
        self.0.len()
    }

    fn read(&mut self, start: usize, out: &mut [f32]) {
        let available = self.0.get(start..).unwrap_or(&[]);
        let n = available.len().min(out.len());
        out[..n].copy_from_slice(&available[..n]);
        out[n..].fill(0.0);
    }
}
```

(`clippy::len_without_is_empty` fires on the trait: add `fn is_empty(&self) -> bool { self.len() == 0 }`
as a provided method.)

`beats/mel.rs`:

```rust
use super::N_MELS;

/// The floor of `power_to_db`.
pub const AMIN: f32 = 1e-10;
/// The dynamic range kept by the onset envelope.
pub const TOP_DB: f32 = 80.0;
const BINS: usize = 1025;

/// Slaney mel scale: linear below 1 kHz, logarithmic above (librosa `htk=False`).
fn hz_to_mel(hz: f64) -> f64 {
    let f_sp = 200.0 / 3.0;
    let min_log_hz = 1_000.0;
    let min_log_mel = min_log_hz / f_sp;
    let logstep = 6.4_f64.ln() / 27.0;
    if hz >= min_log_hz { min_log_mel + (hz / min_log_hz).ln() / logstep } else { hz / f_sp }
}

fn mel_to_hz(mel: f64) -> f64 {
    let f_sp = 200.0 / 3.0;
    let min_log_hz = 1_000.0;
    let min_log_mel = min_log_hz / f_sp;
    let logstep = 6.4_f64.ln() / 27.0;
    if mel >= min_log_mel { min_log_hz * (logstep * (mel - min_log_mel)).exp() } else { f_sp * mel }
}

/// librosa's mel filter matrix (Slaney scale and norm).
pub struct MelBank {
    weights: Vec<f32>,
}

impl MelBank {
    /// The bank for `sample_rate`, `N_FFT` = 2048 and 128 bands, 0 Hz to Nyquist.
    pub fn slaney(sample_rate: u32) -> Self {
        let sr = f64::from(sample_rate);
        let fft_freqs: Vec<f64> = (0..BINS).map(|k| k as f64 * sr / 2_048.0).collect();
        let (low, high) = (hz_to_mel(0.0), hz_to_mel(sr / 2.0));
        let mel_f: Vec<f64> = (0..N_MELS + 2)
            .map(|i| mel_to_hz(low + (high - low) * i as f64 / (N_MELS + 1) as f64))
            .collect();
        let mut weights = vec![0.0_f32; N_MELS * BINS];
        for m in 0..N_MELS {
            let enorm = 2.0 / (mel_f[m + 2] - mel_f[m]);
            for (k, f) in fft_freqs.iter().enumerate() {
                let lower = (f - mel_f[m]) / (mel_f[m + 1] - mel_f[m]);
                let upper = (mel_f[m + 2] - f) / (mel_f[m + 2] - mel_f[m + 1]);
                weights[m * BINS + k] = (lower.min(upper).max(0.0) * enorm) as f32;
            }
        }
        Self { weights }
    }

    /// The weights, row-major 128 × 1025.
    pub fn weights(&self) -> &[f32] {
        &self.weights
    }

    /// One mel frame from one power spectrum.
    pub fn apply(&self, power: &[f32; BINS], out: &mut [f32; N_MELS]) {
        for (m, o) in out.iter_mut().enumerate() {
            let row = &self.weights[m * BINS..(m + 1) * BINS];
            *o = row.iter().zip(power).map(|(w, p)| w * p).sum();
        }
    }
}

/// `10·log10(max(AMIN, value)) − 10·log10(max(AMIN, reference))`.
pub fn power_to_db(value: f32, reference: f32) -> f32 {
    10.0 * value.max(AMIN).log10() - 10.0 * reference.max(AMIN).log10()
}
```

Check against librosa's source (`librosa/filters.py::mel`, `librosa/core/convert.py::hz_to_mel`):
`mel_frequencies` is linear in mel between `hz_to_mel(fmin)` and `hz_to_mel(fmax)` with `n_mels + 2`
points, and the ramps use `fdiff = diff(mel_f)` exactly as above. If the golden test fails by a
constant factor, the norm is the suspect; by a shift, the frequency grid.

- [ ] **Step 4: Run the tests**

Run: `cargo test -p infamous-mir` and `cargo deny check`
Expected: PASS (5 tests); `rustfft` accepted.

- [ ] **Step 5: Gate and commit**

```sh
mise run rs-check
git add Cargo.toml Cargo.lock crates/mir
git commit -m "feat(mir): the spectral front end of librosa's onset strength — STFT, Slaney mel bank, power to dB"
```

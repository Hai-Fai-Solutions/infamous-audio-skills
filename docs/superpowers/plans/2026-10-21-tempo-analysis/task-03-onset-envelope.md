# Task 3 — `mir`: onset envelope

> Task 3 of the tempo analysis plan. Read [`shared-constraints.md`](shared-constraints.md) first.
>
> **Depends on:** 2 · **Can run in parallel with:** 8, 10 · **Shared files:** **M**

librosa's `onset_strength(y, sr, hop_length=256, aggregate=np.median)`, streamed in two passes so
memory stays at one envelope (a 3-hour input at 48 kHz is ≈2 M frames: 8 MB of envelope instead of
1 GB of mel spectrogram):

1. **Pass 1:** every frame's mel power; keep the global maximum `reference` (librosa's `ref=np.max`).
2. **Pass 2:** every frame again: `db[m] = max(power_to_db(mel[m], reference), −TOP_DB)` (the
   maximum is 0 dB by construction, so `top_db` clips at −80); `d[m] = max(0, db_t[m] − db_{t−1}[m])`;
   `raw[t − 1] = median(d)` (numpy's median: the mean of the two middle values of the 128).
3. **Pad and trim** like librosa with `center=True`: `pad = lag + n_fft / (2·hop) = 1 + 4 = 5`
   zeros in front, then truncate to `Stft::frame_count(len)`.

**Files:**
- Create: `crates/mir/src/beats/onset.rs`, `crates/mir/src/beats/progress.rs`
- Create: `crates/mir/tests/envelope_goldens.rs`, `crates/mir/tests/common/mod.rs` (WAV + JSON helpers)
- Modify: `crates/mir/src/beats/mod.rs`, `crates/mir/Cargo.toml` (dev: `hound.workspace = true`)

**Interfaces:**
- Produces:
  - `pub enum Stage { Spectrum, Envelope, Tempo, Beats }` — `Copy, Debug, PartialEq, Eq`
  - `pub struct Cancelled;` — `Debug, PartialEq, Eq` (+ `thiserror::Error` "the analysis was cancelled"; add `thiserror` to `mir` if missing)
  - `pub type Progress<'a> = &'a mut dyn FnMut(Stage, f32) -> bool;` — return `false` to cancel; called at least every 1 000 frames
  - `pub fn onset_envelope(y: &mut dyn SampleSource, sample_rate: u32, progress: Progress<'_>) -> Result<Vec<f32>, Cancelled>`
- `tests/common/mod.rs`: `read_wav(name) -> (u32, Vec<f32>)` (16-bit mono → f32 by `/ 32768`, as
  soundfile reads it) and `golden(name) -> serde_json::Value`

- [ ] **Step 1: Write the failing tests**

`tests/common/mod.rs`:

```rust
#![allow(dead_code, clippy::unwrap_used, clippy::expect_used)]

use std::path::{Path, PathBuf};

pub fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(name)
}

pub fn has(name: &str) -> bool {
    fixture(name).is_file()
}

pub fn read_wav(name: &str) -> (u32, Vec<f32>) {
    let mut reader = hound::WavReader::open(fixture(name)).unwrap();
    let rate = reader.spec().sample_rate;
    let samples = reader.samples::<i16>().map(|s| f32::from(s.unwrap()) / 32_768.0).collect();
    (rate, samples)
}

pub fn golden(name: &str) -> serde_json::Value {
    serde_json::from_slice(&std::fs::read(fixture(name)).unwrap()).unwrap()
}

pub fn floats(v: &serde_json::Value) -> Vec<f32> {
    v.as_array().unwrap().iter().map(|x| x.as_f64().unwrap() as f32).collect()
}

pub const CLIPS: [&str; 4] = ["click_120", "drums_100", "ramp_100_130", "rehearsal"];
```

`tests/envelope_goldens.rs`:

```rust
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use common::*;
use infamous_mir::beats::{Cancelled, SliceSource, Stage, onset_envelope};

#[test]
fn every_envelope_matches_librosa() {
    for clip in CLIPS {
        if !has(&format!("{clip}.wav")) {
            eprintln!("{clip}: no fixture, skipped");
            continue;
        }
        let (rate, y) = read_wav(&format!("{clip}.wav"));
        let env = onset_envelope(&mut SliceSource::new(&y), rate, &mut |_, _| true).unwrap();
        let golden = floats(&golden(&format!("{clip}.golden.json"))["envelope"]);
        assert_eq!(env.len(), golden.len(), "{clip}: frame count");
        let peak = golden.iter().copied().fold(0.0_f32, f32::max).max(1e-9);
        let worst = env.iter().zip(&golden).map(|(a, b)| (a - b).abs()).fold(0.0_f32, f32::max);
        assert!(worst <= 1e-3 * peak, "{clip}: worst {worst}, peak {peak}");
    }
}

#[test]
fn the_first_five_frames_are_padding() {
    let (rate, y) = read_wav("click_120.wav");
    let env = onset_envelope(&mut SliceSource::new(&y), rate, &mut |_, _| true).unwrap();
    assert!(env[..5].iter().all(|v| *v == 0.0));
}

#[test]
fn the_envelope_of_a_short_input_has_one_frame() {
    assert_eq!(onset_envelope(&mut SliceSource::new(&[0.1]), 48_000, &mut |_, _| true).unwrap(), vec![0.0]);
    assert_eq!(onset_envelope(&mut SliceSource::new(&[]), 48_000, &mut |_, _| true).unwrap(), vec![0.0]);
}

#[test]
fn silence_has_a_flat_envelope() {
    let env = onset_envelope(&mut SliceSource::new(&vec![0.0; 48_000]), 48_000, &mut |_, _| true).unwrap();
    assert!(env.iter().all(|v| *v == 0.0));
}

#[test]
fn cancelling_stops_the_work() {
    let (rate, y) = read_wav("drums_100.wav");
    let mut calls = 0;
    let result = onset_envelope(&mut SliceSource::new(&y), rate, &mut |stage, _| {
        calls += 1;
        stage != Stage::Envelope
    });
    assert_eq!(result, Err(Cancelled));
    assert!(calls >= 1);
}

#[test]
fn progress_reaches_one_for_both_passes() {
    let (rate, y) = read_wav("click_120.wav");
    let mut last = std::collections::BTreeMap::new();
    onset_envelope(&mut SliceSource::new(&y), rate, &mut |stage, f| {
        last.insert(format!("{stage:?}"), f);
        true
    })
    .unwrap();
    assert_eq!(last.get("Spectrum"), Some(&1.0));
    assert_eq!(last.get("Envelope"), Some(&1.0));
}
```

- [ ] **Step 2: Run the tests to see them fail**

Run: `cargo test -p infamous-mir --test envelope_goldens`
Expected: FAIL to compile — `onset_envelope`, `Stage`, `Cancelled` not found.

- [ ] **Step 3: Implement**

`beats/progress.rs`:

```rust
/// A stage of the analysis, for progress reports.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    /// Pass 1: the spectrum's maximum.
    Spectrum,
    /// Pass 2: the onset envelope.
    Envelope,
    /// The tempo estimate.
    Tempo,
    /// The beat tracker.
    Beats,
}

/// The analysis was cancelled through its progress callback.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("the analysis was cancelled")]
pub struct Cancelled;

/// Progress callback: the stage and its fraction 0…1; `false` cancels.
pub type Progress<'a> = &'a mut dyn FnMut(Stage, f32) -> bool;

/// How often the long loops report.
pub(crate) const REPORT_EVERY: usize = 1_000;
```

`beats/onset.rs`:

```rust
use super::progress::{Cancelled, Progress, REPORT_EVERY, Stage};
use super::{HOP, MelBank, N_FFT, N_MELS, SampleSource, Stft, TOP_DB, power_to_db};

/// Frames of padding in front: `lag + n_fft / (2·hop)`.
const PAD: usize = 1 + N_FFT / (2 * HOP);

/// numpy's median of an even-length slice (sorted in place).
fn median(values: &mut [f32; N_MELS]) -> f32 {
    values.sort_unstable_by(f32::total_cmp);
    (values[N_MELS / 2 - 1] + values[N_MELS / 2]) / 2.0
}

fn report(progress: &mut dyn FnMut(Stage, f32) -> bool, stage: Stage, done: usize, total: usize) -> Result<(), Cancelled> {
    if progress(stage, done as f32 / total.max(1) as f32) { Ok(()) } else { Err(Cancelled) }
}

/// librosa's onset strength (median aggregate, centred), in two passes.
pub fn onset_envelope(y: &mut dyn SampleSource, sample_rate: u32, progress: Progress<'_>) -> Result<Vec<f32>, Cancelled> {
    let frames = Stft::frame_count(y.len());
    let mut stft = Stft::new();
    let bank = MelBank::slaney(sample_rate);
    let mut power = [0.0_f32; 1025];
    let mut mel = [0.0_f32; N_MELS];

    // Pass 1: the global maximum (ref=np.max).
    let mut reference = 0.0_f32;
    for t in 0..frames {
        if t % REPORT_EVERY == 0 { report(&mut *progress, Stage::Spectrum, t, frames)?; }
        stft.power(&mut *y, t, &mut power);
        bank.apply(&power, &mut mel);
        reference = mel.iter().copied().fold(reference, f32::max);
    }
    report(&mut *progress, Stage::Spectrum, frames, frames)?;

    // Pass 2: dB, lag-1 difference, half-wave rectify, median across bands.
    let mut env = vec![0.0_f32; frames];
    let mut previous = [0.0_f32; N_MELS];
    let mut diff = [0.0_f32; N_MELS];
    for t in 0..frames {
        if t % REPORT_EVERY == 0 { report(&mut *progress, Stage::Envelope, t, frames)?; }
        stft.power(&mut *y, t, &mut power);
        bank.apply(&power, &mut mel);
        let mut db = [0.0_f32; N_MELS];
        for (d, m) in db.iter_mut().zip(&mel) {
            *d = power_to_db(*m, reference).max(-TOP_DB);
        }
        if t > 0 {
            for ((d, now), before) in diff.iter_mut().zip(&db).zip(&previous) {
                *d = (now - before).max(0.0);
            }
            let at = t - 1 + PAD;
            if at < frames {
                env[at] = median(&mut diff);
            }
        }
        previous = db;
    }
    report(&mut *progress, Stage::Envelope, frames, frames)?;
    Ok(env)
}
```

When `reference` is 0 (silence), `power_to_db(0, 0) = 0` everywhere and the envelope is flat — the
test `silence_has_a_flat_envelope` holds. librosa computes in `float32` for the mel power and in
`float64` in parts of `power_to_db`; if the golden comparison is just above the tolerance, compute
`db` in `f64` and say so in your report — do not widen the tolerance.

- [ ] **Step 4: Run the tests**

Run: `cargo test -p infamous-mir`
Expected: PASS.

- [ ] **Step 5: Gate and commit**

```sh
mise run rs-check
git add crates/mir
git commit -m "feat(mir): librosa's onset strength in two passes, matching the v0.11.0 goldens"
```

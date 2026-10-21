# Task 5 — `mir`: DP beat tracker

> Task 5 of the tempo analysis plan. Read [`shared-constraints.md`](shared-constraints.md) first.
>
> **Depends on:** 4 · **Can run in parallel with:** none · **Shared files:** **M**

librosa 0.11.0's `beat.beat_track(onset_envelope, sr, hop_length=256, start_bpm, tightness=300,
trim=True)` and the top-level `analyse` that v0.11.0's `LibrosaBeatTracker.track` was:
envelope → estimate (prior 120) → `start = hint or estimate` → beat track.

**Port from the source, not from memory.** Get librosa 0.11.0's `beat.py` (`pip download
librosa==0.11.0 --no-deps`, unzip, `librosa/beat.py`) and port `beat_track`, `__beat_tracker`,
`__normalize_onsets`, `__beat_local_score`, `__beat_track_dp`, `__last_beat`, `__dp_backtrack` and
`__trim_beats` line by line. The structure below is what those functions do in 0.10/0.11; where the
source differs, the source wins, and the goldens decide.

1. `beat_track` re-estimates the tempo itself: `bpm = tempo(onset_envelope, sr, hop_length,
   start_bpm=start_bpm)` — the hint is the **centre of the prior**, not the tempo. An all-zero
   envelope → no beats.
2. `frames_per_beat = round(frame_rate · 60 / bpm)` with `frame_rate = sr / hop`.
3. `normalize_onsets`: `env / (std(env, ddof=1) + tiny)`.
4. `local_score = convolve(norm_env, gaussian, mode="same")`, `gaussian[k] = exp(−0.5 · (k · 32 / fpb)²)`
   for `k = −fpb…fpb`.
5. DP: for each frame *i*, the best predecessor `loc` in `i − round(fpb/2)` down to `i − 2·fpb`
   (stop below 0) maximising `cumscore[loc] − tightness · (ln(i − loc) − ln(fpb))²`;
   `cumscore[i] = local_score[i] + best` (or `local_score[i]` when there is none); while no beat has
   started and `local_score[i] < 0.01 · max(local_score)`, `backlink[i] = −1`.
6. Last beat: the last local maximum of `cumscore` above half the median of the local maxima.
7. Backtrack from it through `backlink`.
8. Trim: beats at the start and the end whose local score is below
   `0.5 · rms(convolve(local_score[beats], hann(5)))` are dropped (`trim=True`).
9. Beat sample positions = `frame · hop` (librosa's `frames_to_time · sr`).

**Files:**
- Create: `crates/mir/src/beats/track.rs`, `crates/mir/src/beats/analyse.rs`
- Create: `crates/mir/tests/beat_goldens.rs`; extend `crates/mir/tests/common/mod.rs` (`f_measure`)
- Modify: `crates/mir/src/beats/mod.rs`, `crates/mir/src/lib.rs` (re-export `analyse`, `Analysis`)

**Interfaces:**
- Consumes: Tasks 3–4.
- Produces:
  - `pub const TIGHTNESS: f64 = 300.0`
  - `pub fn track_beats(envelope: &[f32], sample_rate: u32, start_bpm: f64, tightness: f64, progress: Progress<'_>) -> Result<Vec<usize>, Cancelled>` — envelope frame indices, ascending
  - `pub struct Analysis { pub estimate_bpm: f64, pub beats: Vec<u64> }` — `beats` in **samples** at `sample_rate`, ascending; `Clone, Debug, PartialEq`
  - `pub fn analyse(y: &mut dyn SampleSource, sample_rate: u32, factor: i8, progress: Progress<'_>) -> Result<Analysis, Cancelled>`
    — `factor` −2…2: the hint is `estimate · 2^factor`; silence → `estimate_bpm = 0`, no beats
  - `pub const ALGORITHM_VERSION: u32 = 1` (part of the analysis key, spec section 2)

- [ ] **Step 1: Write the failing tests**

`tests/common/mod.rs` (append):

```rust
/// Beat F-measure with a tolerance of `tolerance` samples (each reference beat matches at most once).
pub fn f_measure(found: &[u64], reference: &[u64], tolerance: u64) -> f64 {
    if found.is_empty() && reference.is_empty() { return 1.0; }
    if found.is_empty() || reference.is_empty() { return 0.0; }
    let mut used = vec![false; reference.len()];
    let mut hits = 0_usize;
    for f in found {
        if let Some(i) = (0..reference.len()).find(|&i| !used[i] && reference[i].abs_diff(*f) <= tolerance) {
            used[i] = true;
            hits += 1;
        }
    }
    let precision = hits as f64 / found.len() as f64;
    let recall = hits as f64 / reference.len() as f64;
    if hits == 0 { 0.0 } else { 2.0 * precision * recall / (precision + recall) }
}

pub fn frames_to_samples(v: &serde_json::Value, hop: u64) -> Vec<u64> {
    v.as_array().unwrap().iter().map(|x| x.as_u64().unwrap() * hop).collect()
}
```

`tests/beat_goldens.rs`:

```rust
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use common::*;
use infamous_mir::beats::{Analysis, SliceSource, analyse};

/// ±70 ms at 48 kHz.
const TOLERANCE: u64 = 3_360;

fn run(clip: &str, factor: i8) -> (Analysis, serde_json::Value) {
    let (rate, y) = read_wav(&format!("{clip}.wav"));
    (analyse(&mut SliceSource::new(&y), rate, factor, &mut |_, _| true).unwrap(), golden(&format!("{clip}.golden.json")))
}

#[test]
fn the_beats_match_librosa() {
    for clip in CLIPS {
        if !has(&format!("{clip}.wav")) { continue; }
        let (got, golden) = run(clip, 0);
        let reference = frames_to_samples(&golden["beats"], 256);
        let f = f_measure(&got.beats, &reference, TOLERANCE);
        assert!(f >= 0.98, "{clip}: F = {f} ({} found, {} reference)", got.beats.len(), reference.len());
    }
}

#[test]
fn a_start_bpm_twice_the_tempo_finds_twice_the_beats() {
    for clip in ["click_120", "drums_100"] {
        let (got, golden) = run(clip, 1);
        let reference = frames_to_samples(&golden["beats_double"], 256);
        let f = f_measure(&got.beats, &reference, TOLERANCE);
        assert!(f >= 0.98, "{clip} ×2: F = {f}");
    }
}

#[test]
fn the_estimate_is_reported() {
    let (got, golden) = run("click_120", 0);
    let reference = golden["estimate"].as_f64().unwrap();
    assert!((got.estimate_bpm - reference).abs() <= 0.005 * reference);
}

#[test]
fn silence_has_no_beats() {
    let got = analyse(&mut SliceSource::new(&vec![0.0; 48_000 * 10]), 48_000, 0, &mut |_, _| true).unwrap();
    assert!(got.beats.is_empty());
    assert_eq!(got.estimate_bpm, 0.0);
}

#[test]
fn a_one_frame_input_has_no_beats() {
    let got = analyse(&mut SliceSource::new(&[0.3]), 48_000, 0, &mut |_, _| true).unwrap();
    assert!(got.beats.len() <= 1);
}

#[test]
fn the_result_is_deterministic() {
    let (a, _) = run("drums_100", 0);
    let (b, _) = run("drums_100", 0);
    assert_eq!(a, b);
}

#[test]
fn beats_are_ascending_and_inside_the_signal() {
    let (rate, y) = read_wav("ramp_100_130.wav");
    let got = analyse(&mut SliceSource::new(&y), rate, 0, &mut |_, _| true).unwrap();
    assert!(got.beats.windows(2).all(|w| w[0] < w[1]));
    assert!(got.beats.iter().all(|b| *b <= y.len() as u64));
}
```

- [ ] **Step 2: Run the tests to see them fail**

Run: `cargo test -p infamous-mir --release --test beat_goldens`
Expected: FAIL to compile — `analyse`, `Analysis` not found.

- [ ] **Step 3: Implement**

`beats/track.rs` — the port of the nine steps above. A skeleton with the parts that are fixed:

```rust
use super::progress::{Cancelled, Progress, REPORT_EVERY, Stage};
use super::{HOP, TempoPrior, estimate_tempo};

/// The tightness v0.11.0 used for mapping a take (`ANALYSIS_TIGHTNESS`).
pub const TIGHTNESS: f64 = 300.0;

/// librosa's dynamic-programming beat tracker; envelope frame indices.
pub fn track_beats(envelope: &[f32], sample_rate: u32, start_bpm: f64, tightness: f64, progress: Progress<'_>) -> Result<Vec<usize>, Cancelled> {
    if envelope.iter().all(|v| *v == 0.0) {
        return Ok(Vec::new());
    }
    let prior = TempoPrior { start_bpm, ..TempoPrior::default() };
    let bpm = estimate_tempo(envelope, sample_rate, prior, &mut *progress)?;
    if bpm <= 0.0 {
        return Ok(Vec::new());
    }
    let frame_rate = f64::from(sample_rate) / HOP as f64;
    let fpb = (frame_rate * 60.0 / bpm).round().max(1.0);
    let local = local_score(&normalize(envelope), fpb);
    let (backlink, cumscore) = dp(&local, fpb, tightness, &mut *progress)?;
    let Some(tail) = last_beat(&cumscore) else { return Ok(Vec::new()) };
    let mut beats = Vec::new();
    let mut n = tail as isize;
    while n >= 0 {
        beats.push(n as usize);
        n = backlink[n as usize];
    }
    beats.reverse();
    Ok(trim(&local, beats))
}
```

with `normalize`, `local_score`, `dp`, `last_beat` and `trim` as private functions ported from the
source (`dp` reports `Stage::Beats` every `REPORT_EVERY` frames and returns `Err(Cancelled)` when the
callback says so; `backlink: Vec<isize>` with −1 for "none").

`beats/analyse.rs`:

```rust
use super::progress::{Cancelled, Progress};
use super::{HOP, SampleSource, TIGHTNESS, TempoPrior, estimate_tempo, onset_envelope, track_beats};

/// The version of the whole analysis; part of every analysis key.
pub const ALGORITHM_VERSION: u32 = 1;

/// What an analysis found.
#[derive(Debug, Clone, PartialEq)]
pub struct Analysis {
    /// The tempo estimate (prior 120 BPM); 0 for silence.
    pub estimate_bpm: f64,
    /// Beat positions in samples, ascending.
    pub beats: Vec<u64>,
}

/// v0.11.0's beat tracking of a mono signal; `factor` scales the hint by `2^factor`.
pub fn analyse(y: &mut dyn SampleSource, sample_rate: u32, factor: i8, progress: Progress<'_>) -> Result<Analysis, Cancelled> {
    let envelope = onset_envelope(&mut *y, sample_rate, &mut *progress)?;
    let estimate = estimate_tempo(&envelope, sample_rate, TempoPrior::default(), &mut *progress)?;
    if estimate <= 0.0 {
        return Ok(Analysis { estimate_bpm: 0.0, beats: Vec::new() });
    }
    let start = estimate * 2.0_f64.powi(i32::from(factor.clamp(-2, 2)));
    let frames = track_beats(&envelope, sample_rate, start, TIGHTNESS, &mut *progress)?;
    Ok(Analysis {
        estimate_bpm: estimate,
        beats: frames.into_iter().map(|f| (f * HOP) as u64).collect(),
    })
}
```

The tempogram runs twice (once for the estimate, once inside `track_beats`), exactly as v0.11.0
did; a 3-hour input costs two minutes in the background job. Keep it identical first; an
optimisation (pass the estimate through when `factor == 0`) is allowed only if the goldens stay
green, and goes in its own commit.

- [ ] **Step 4: Run the tests**

Run: `cargo test -p infamous-mir --release`
Expected: PASS. Record each clip's F-measure in your report.

- [ ] **Step 5: Gate and commit**

```sh
mise run rs-check
git add crates/mir
git commit -m "feat(mir): librosa's dynamic-programming beat tracker and v0.11.0's analysis, on the goldens"
```

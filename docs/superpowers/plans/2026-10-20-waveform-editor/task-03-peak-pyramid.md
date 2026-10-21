# Task 3 — `dsp`: `PeakBuilder` and `PeakPyramid`

> Task 3 of the waveform editor plan. Read [`shared-constraints.md`](shared-constraints.md) first.
>
> **Depends on:** 0 · **Can run in parallel with:** 1, 8, 14 · **Shared files:** `crates/dsp/src/lib.rs`, `crates/dsp/Cargo.toml`

The waveform data (spec section 4, W14): a streaming builder that folds the channels by min of mins
and max of maxes into level-0 buckets of 128 frames, and a pyramid whose level *n* has buckets of
`128 · 4ⁿ` frames, up to the first level with at most one bucket. Pure, no I/O, no logging.

**Files:**
- Create: `crates/dsp/src/peaks.rs`
- Modify: `crates/dsp/src/lib.rs` (`mod peaks;` and the `pub use`), `crates/dsp/Cargo.toml`
  (`thiserror.workspace = true`)

**Interfaces:**
- Consumes: nothing of ours.
- Produces (re-exported from `infamous_dsp`):
  - `pub const PEAK_BASE_FRAMES: u32 = 128`, `pub const PEAK_LEVEL_FACTOR: u32 = 4`
  - `PeakPair { pub min: i16, pub max: i16 }` — `Copy, PartialEq, Eq, Debug, Default`
  - `PeakBuilder::new(channels: usize) -> PeakBuilder`; `push(&mut self, interleaved: &[f32])`;
    `finish(self) -> PeakPyramid`
  - `PeakPyramid` — `Clone, PartialEq, Eq, Debug`; `frames() -> u64`; `base_frames() -> u32`;
    `level_count() -> usize` (≥ 1); `bucket_frames(level) -> u64`; `level(level) -> &[PeakPair]`
    (empty slice for a level that does not exist);
    `PeakPyramid::from_levels(frames: u64, base_frames: u32, levels: Vec<Vec<PeakPair>>) -> Result<PeakPyramid, PeakError>`
    (the reader of a peak file uses it; it checks every length)
  - `PeakError::{Shape(&'static str)}`
  - `fn to_peak_sample(x: f32) -> i16` — `NaN`/∞ → 0, clamp to ±1, `round(x · 32767)`

- [ ] **Step 1: Write the failing tests**

Create `crates/dsp/src/peaks.rs` with the tests module only:

```rust
//! Peaks for waveform display: min/max per bucket, at several resolutions (spec section 4).

#[cfg(test)]
mod tests {
    use super::*;

    fn build(channels: usize, samples: &[f32], chunk: usize) -> PeakPyramid {
        let mut b = PeakBuilder::new(channels);
        for part in samples.chunks(chunk * channels) {
            b.push(part);
        }
        b.finish()
    }

    /// Deterministic noise in −1.2 … 1.2 (a little above full scale on purpose).
    fn noise(n: usize) -> Vec<f32> {
        let mut x: u32 = 0x1234_5678;
        (0..n)
            .map(|_| {
                x ^= x << 13;
                x ^= x >> 17;
                x ^= x << 5;
                (x as f32 / u32::MAX as f32) * 2.4 - 1.2
            })
            .collect()
    }

    #[test]
    fn level_zero_matches_a_brute_force_min_max() {
        let samples = noise(10_000);
        let p = build(1, &samples, 333);
        let expect: Vec<PeakPair> = samples
            .chunks(PEAK_BASE_FRAMES as usize)
            .map(|c| PeakPair {
                min: to_peak_sample(c.iter().copied().fold(f32::INFINITY, f32::min)),
                max: to_peak_sample(c.iter().copied().fold(f32::NEG_INFINITY, f32::max)),
            })
            .collect();
        assert_eq!(p.level(0), expect.as_slice());
    }

    #[test]
    fn the_result_does_not_depend_on_how_the_input_was_chunked() {
        let samples = noise(9_001 * 2);
        assert_eq!(build(2, &samples, 1), build(2, &samples, 4_096));
    }

    #[test]
    fn every_level_is_four_times_coarser_and_agrees_with_level_zero() {
        let p = build(1, &noise(100_000), 1_000);
        assert_eq!(p.bucket_frames(0), 128);
        assert_eq!(p.bucket_frames(1), 512);
        for level in 1..p.level_count() {
            let below = p.level(level - 1);
            for (i, pair) in p.level(level).iter().enumerate() {
                let group = &below[i * 4..(i * 4 + 4).min(below.len())];
                assert_eq!(pair.min, group.iter().map(|g| g.min).min().unwrap());
                assert_eq!(pair.max, group.iter().map(|g| g.max).max().unwrap());
            }
        }
        assert!(p.level(p.level_count() - 1).len() <= 1, "the top level has at most one bucket");
    }

    #[test]
    fn stereo_is_folded_by_the_outer_peaks_so_opposite_channels_are_not_silent() {
        // Left = +0.5, right = −0.5: a mean would be 0 everywhere.
        let samples: Vec<f32> = (0..256).flat_map(|_| [0.5, -0.5]).collect();
        let p = build(2, &samples, 64);
        assert_eq!(p.level(0)[0], PeakPair { min: to_peak_sample(-0.5), max: to_peak_sample(0.5) });
    }

    #[test]
    fn samples_above_full_scale_clamp_and_do_not_wrap() {
        assert_eq!(to_peak_sample(3.0), i16::MAX);
        assert_eq!(to_peak_sample(-3.0), -i16::MAX);
        assert_eq!(to_peak_sample(1.0), i16::MAX);
    }

    #[test]
    fn non_finite_samples_count_as_silence() {
        assert_eq!(to_peak_sample(f32::NAN), 0);
        let p = build(1, &[f32::NAN, f32::INFINITY, 0.25], 3);
        assert_eq!(p.level(0)[0], PeakPair { min: 0, max: to_peak_sample(0.25) });
    }

    #[test]
    fn a_one_frame_source_has_one_level() {
        let p = build(1, &[0.1], 1);
        assert_eq!((p.frames(), p.level_count(), p.level(0).len()), (1, 1, 1));
    }

    #[test]
    fn an_empty_source_still_has_one_empty_level() {
        let p = PeakBuilder::new(2).finish();
        assert_eq!((p.frames(), p.level_count(), p.level(0).len()), (0, 1, 0));
    }

    #[test]
    fn the_partial_last_bucket_is_kept() {
        let p = build(1, &noise(130), 130);
        assert_eq!(p.level(0).len(), 2, "128 + 2 frames are two buckets");
    }

    #[test]
    fn a_level_that_does_not_exist_is_empty() {
        let p = build(1, &noise(10), 10);
        assert!(p.level(99).is_empty());
    }

    #[test]
    fn from_levels_accepts_what_the_builder_makes_and_refuses_wrong_lengths() {
        let p = build(1, &noise(5_000), 500);
        let levels: Vec<Vec<PeakPair>> = (0..p.level_count()).map(|l| p.level(l).to_vec()).collect();
        assert_eq!(PeakPyramid::from_levels(p.frames(), PEAK_BASE_FRAMES, levels.clone()).unwrap(), p);

        let mut short = levels.clone();
        short[0].pop();
        assert!(PeakPyramid::from_levels(p.frames(), PEAK_BASE_FRAMES, short).is_err());
        let mut missing = levels.clone();
        missing.pop();
        assert!(PeakPyramid::from_levels(p.frames(), PEAK_BASE_FRAMES, missing).is_err());
        assert!(PeakPyramid::from_levels(p.frames(), 0, levels.clone()).is_err());
        let inverted = vec![vec![PeakPair { min: 10, max: -10 }]];
        assert!(PeakPyramid::from_levels(1, PEAK_BASE_FRAMES, inverted).is_err());
    }
}
```

Add `mod peaks;` and
`pub use peaks::{PEAK_BASE_FRAMES, PEAK_LEVEL_FACTOR, PeakBuilder, PeakError, PeakPair, PeakPyramid, to_peak_sample};`
to `lib.rs`.

- [ ] **Step 2: Run the tests to see them fail**

Run: `cargo test -p infamous-dsp peaks::`
Expected: FAIL to compile — `PeakBuilder`, `PeakPyramid`, `to_peak_sample` not found.

- [ ] **Step 3: Implement**

```rust
/// Frames per bucket of level 0.
pub const PEAK_BASE_FRAMES: u32 = 128;
/// Each level's bucket is this many times the one below.
pub const PEAK_LEVEL_FACTOR: u32 = 4;

/// The lowest and highest sample of one bucket, scaled to `i16`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PeakPair {
    /// The lowest sample.
    pub min: i16,
    /// The highest sample.
    pub max: i16,
}

/// Why a pyramid's data does not fit together.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum PeakError {
    /// A length, the base or a pair is not what the frame count implies.
    #[error("peak data has the wrong shape: {0}")]
    Shape(&'static str),
}

/// A sample as a peak value: non-finite is silence, the range is clamped to ±1.
pub fn to_peak_sample(x: f32) -> i16 {
    if !x.is_finite() {
        return 0;
    }
    // Clamped to ±1, so the product is within ±32767 and the cast cannot wrap.
    (x.clamp(-1.0, 1.0) * f32::from(i16::MAX)).round() as i16
}

/// Min/max peaks of one source at several resolutions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PeakPyramid {
    frames: u64,
    base_frames: u32,
    levels: Vec<Vec<PeakPair>>,
}

/// How many buckets of `bucket` frames cover `frames`.
fn buckets(frames: u64, bucket: u64) -> u64 {
    frames.div_ceil(bucket)
}

/// How many levels a source of `frames` has: up to the first with at most one bucket.
fn level_count_for(frames: u64, base: u64) -> usize {
    let mut count = 1;
    let mut bucket = base;
    while buckets(frames, bucket) > 1 {
        bucket = bucket.saturating_mul(u64::from(PEAK_LEVEL_FACTOR));
        count += 1;
    }
    count
}

/// Level `n + 1` from level `n`: every four buckets become one.
fn coarser(below: &[PeakPair]) -> Vec<PeakPair> {
    below
        .chunks(PEAK_LEVEL_FACTOR as usize)
        .map(|group| PeakPair {
            min: group.iter().map(|p| p.min).min().unwrap_or(0),
            max: group.iter().map(|p| p.max).max().unwrap_or(0),
        })
        .collect()
}

impl PeakPyramid {
    /// Rebuilds a pyramid from stored levels, checking that every length fits `frames`.
    pub fn from_levels(
        frames: u64,
        base_frames: u32,
        levels: Vec<Vec<PeakPair>>,
    ) -> Result<Self, PeakError> {
        if base_frames == 0 {
            return Err(PeakError::Shape("the base bucket is zero"));
        }
        let base = u64::from(base_frames);
        if levels.len() != level_count_for(frames, base) {
            return Err(PeakError::Shape("the number of levels does not fit the length"));
        }
        let mut bucket = base;
        for level in &levels {
            if level.len() as u64 != buckets(frames, bucket) {
                return Err(PeakError::Shape("a level has the wrong number of buckets"));
            }
            if level.iter().any(|p| p.min > p.max) {
                return Err(PeakError::Shape("a bucket's minimum is above its maximum"));
            }
            bucket = bucket.saturating_mul(u64::from(PEAK_LEVEL_FACTOR));
        }
        Ok(Self { frames, base_frames, levels })
    }

    /// Frames of the source.
    pub fn frames(&self) -> u64 {
        self.frames
    }

    /// Frames per bucket of level 0.
    pub fn base_frames(&self) -> u32 {
        self.base_frames
    }

    /// Number of levels; at least one.
    pub fn level_count(&self) -> usize {
        self.levels.len()
    }

    /// Frames per bucket of `level`.
    pub fn bucket_frames(&self, level: usize) -> u64 {
        let factor = u64::from(PEAK_LEVEL_FACTOR).saturating_pow(level as u32);
        u64::from(self.base_frames).saturating_mul(factor)
    }

    /// The buckets of `level`; empty when the level does not exist.
    pub fn level(&self, level: usize) -> &[PeakPair] {
        self.levels.get(level).map_or(&[], Vec::as_slice)
    }
}

/// Builds a [`PeakPyramid`] from interleaved samples, chunk by chunk.
#[derive(Debug, Clone)]
pub struct PeakBuilder {
    channels: usize,
    frames: u64,
    in_bucket: u32,
    current: Option<PeakPair>,
    level0: Vec<PeakPair>,
}

impl PeakBuilder {
    /// A builder for `channels` interleaved channels (at least one).
    pub fn new(channels: usize) -> Self {
        Self { channels: channels.max(1), frames: 0, in_bucket: 0, current: None, level0: Vec::new() }
    }

    /// Adds interleaved samples; a trailing partial frame is ignored.
    pub fn push(&mut self, interleaved: &[f32]) {
        for frame in interleaved.chunks_exact(self.channels) {
            let mut low = i16::MAX;
            let mut high = i16::MIN;
            for &s in frame {
                let v = to_peak_sample(s);
                low = low.min(v);
                high = high.max(v);
            }
            let pair = self.current.get_or_insert(PeakPair { min: low, max: high });
            pair.min = pair.min.min(low);
            pair.max = pair.max.max(high);
            self.frames += 1;
            self.in_bucket += 1;
            if self.in_bucket == PEAK_BASE_FRAMES {
                self.level0.extend(self.current.take());
                self.in_bucket = 0;
            }
        }
    }

    /// The finished pyramid.
    pub fn finish(mut self) -> PeakPyramid {
        self.level0.extend(self.current.take());
        let count = level_count_for(self.frames, u64::from(PEAK_BASE_FRAMES));
        let mut levels = vec![self.level0];
        while levels.len() < count {
            let next = coarser(levels.last().map_or(&[], Vec::as_slice));
            levels.push(next);
        }
        PeakPyramid { frames: self.frames, base_frames: PEAK_BASE_FRAMES, levels }
    }
}
```

The `push` loop uses no allocation besides the growing `level0`; the builder never runs on the audio
thread (it runs in the peaks job, Task 12), so the module doc says "used by jobs, not real time"
instead of the crate's `process()` rule.

- [ ] **Step 4: Run the tests**

Run: `cargo test -p infamous-dsp peaks::`
Expected: PASS (11 tests).

- [ ] **Step 5: Gate and commit**

```sh
mise run rs-check
git add crates/dsp Cargo.lock
git commit -m "feat(dsp): a peak pyramid for waveforms — outer-peak stereo fold, clamped, four times coarser per level"
```

## Plan notes (fixed 2026-10-20 with the code)

- The Step 1 snippet shows `#[cfg(test)] mod tests` at the top of `peaks.rs`; in the final
  file it must be at the **end**: `clippy::items_after_test_module` is in `clippy::all`
  (deny), so no item may follow the test module.
- `cargo fmt` (no `rustfmt.toml`, default width) reflows a few of the snippet's long lines;
  rustfmt output is authoritative over the snippet's layout.
- Step 5's staging command is `git add crates/dsp Cargo.lock`: adding `thiserror` to
  `crates/dsp/Cargo.toml` changes `Cargo.lock` (the `infamous-dsp` entry gains the
  dependency), and leaving it out would commit a manifest that disagrees with the lock.

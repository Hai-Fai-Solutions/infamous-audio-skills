# Task 6 — `domain`: tempo settings, analysis key, beat grid

> Task 6 of the tempo analysis plan. Read [`shared-constraints.md`](shared-constraints.md) first.
>
> **Depends on:** 0 · **Can run in parallel with:** 1, 12 · **Shared files:** `crates/domain/src/lib.rs`

The value types of spec section 2 and every derived number, pure: the user's settings, the key that
says what a grid was computed from, and the grid with its median, curve, suspects, bar numbering and
nearest beat/bar.

**Files:**
- Create: `crates/domain/src/tempo.rs`
- Modify: `crates/domain/src/lib.rs`

**Interfaces** (re-exported from `infamous_domain`):
- `TempoFactor` — `TempoFactor::new(i8) -> Result<TempoFactor, TempoError>` (−2…2), `value() -> i8`, `Default` = 0
- `BeatsPerBar` — `BeatsPerBar::new(u8) -> Result<BeatsPerBar, TempoError>` (2…7), `value() -> u8`, `Default` = 4
- `TempoSettings { pub excluded: BTreeSet<StemId>, pub factor: TempoFactor, pub downbeat: Option<FrameCount>, pub beats_per_bar: BeatsPerBar }` — `Default`, `Clone, PartialEq, Eq, Debug`
- `AnalysisKey(String)` — `AnalysisKey::new(algorithm: u32, factor: TempoFactor, cache_keys: &[CacheKey]) -> AnalysisKey` (keys sorted inside), `as_str()`, `AnalysisKey::parse(&str) -> AnalysisKey` (any text; equality is all that matters)
- `BeatGrid` — `BeatGrid::new(key: AnalysisKey, beats: Vec<FrameCount>, estimate_bpm: f64) -> Result<BeatGrid, TempoError>`;
  `key()`, `beats() -> &[FrameCount]`, `estimate_bpm() -> f64`, `is_empty()`,
  `median_bpm(rate: SampleRate) -> Option<f64>`, `curve(rate) -> Vec<(FrameCount, f64)>`,
  `suspects() -> Vec<usize>`, `downbeat_index(&TempoSettings) -> usize`,
  `bar_beat(index: usize, &TempoSettings) -> (i64, u8)`, `nearest_beat(FrameCount) -> Option<FrameCount>`,
  `nearest_bar(FrameCount, &TempoSettings) -> Option<FrameCount>`, `bpm_at(FrameCount, rate) -> Option<f64>`
- `TempoError::{FactorOutOfRange(i8), MeterOutOfRange(u8), BeatsNotIncreasing, EstimateNotFinite}`
- `pub const SUSPECT_TOLERANCE: f64 = 0.12`, `pub const CURVE_WINDOW: usize = 4`

- [ ] **Step 1: Write the failing tests**

`crates/domain/src/tempo.rs`:

```rust
//! Tempo: the user's settings and the beat grid an analysis found (spec section 2).

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{CacheKey, StemId};
    use infamous_units::{FrameCount, SampleRate};

    const RATE: SampleRate = SampleRate(48_000);

    /// Beats every `interval` frames from `start`, `n` of them.
    fn grid(start: u64, interval: u64, n: u64) -> BeatGrid {
        let beats = (0..n).map(|i| FrameCount(start + i * interval)).collect();
        BeatGrid::new(AnalysisKey::parse("k"), beats, 120.0).unwrap()
    }

    fn settings(downbeat: Option<u64>, per_bar: u8) -> TempoSettings {
        TempoSettings {
            downbeat: downbeat.map(FrameCount),
            beats_per_bar: BeatsPerBar::new(per_bar).unwrap(),
            ..TempoSettings::default()
        }
    }

    #[test]
    fn the_ranges_are_checked() {
        assert!(TempoFactor::new(2).is_ok() && TempoFactor::new(-2).is_ok());
        assert_eq!(TempoFactor::new(3), Err(TempoError::FactorOutOfRange(3)));
        assert_eq!(BeatsPerBar::new(1), Err(TempoError::MeterOutOfRange(1)));
        assert_eq!(BeatsPerBar::new(8), Err(TempoError::MeterOutOfRange(8)));
        assert_eq!(TempoSettings::default().beats_per_bar.value(), 4);
    }

    #[test]
    fn the_key_does_not_depend_on_the_order_of_the_stems() {
        let a = AnalysisKey::new(1, TempoFactor::default(), &[CacheKey("b".into()), CacheKey("a".into())]);
        let b = AnalysisKey::new(1, TempoFactor::default(), &[CacheKey("a".into()), CacheKey("b".into())]);
        assert_eq!(a, b);
        assert_eq!(a.as_str(), "mir-beats-1|f0|a|b");
        let doubled = AnalysisKey::new(1, TempoFactor::new(1).unwrap(), &[CacheKey("a".into())]);
        assert_eq!(doubled.as_str(), "mir-beats-1|f1|a");
    }

    #[test]
    fn a_grid_refuses_beats_out_of_order_and_a_bad_estimate() {
        let k = AnalysisKey::parse("k");
        assert_eq!(BeatGrid::new(k.clone(), vec![FrameCount(5), FrameCount(5)], 1.0), Err(TempoError::BeatsNotIncreasing));
        assert_eq!(BeatGrid::new(k.clone(), vec![], f64::NAN), Err(TempoError::EstimateNotFinite));
        assert!(BeatGrid::new(k, vec![], 0.0).unwrap().is_empty());
    }

    #[test]
    fn the_median_tempo_follows_the_intervals() {
        assert_eq!(grid(0, 24_000, 10).median_bpm(RATE), Some(120.0));
    }

    #[test]
    fn median_and_curve_need_two_beats() {
        assert_eq!(grid(0, 24_000, 1).median_bpm(RATE), None);
        assert!(grid(0, 24_000, 1).curve(RATE).is_empty());
        assert_eq!(grid(0, 24_000, 0).bpm_at(FrameCount(5), RATE), None);
    }

    #[test]
    fn the_curve_has_one_point_per_window_of_four_intervals() {
        let curve = grid(0, 24_000, 13).curve(RATE);
        assert_eq!(curve.len(), 3, "12 intervals, windows of 4");
        assert_eq!(curve[1], (FrameCount(96_000), 120.0));
    }

    #[test]
    fn an_interval_twelve_percent_off_the_median_is_suspect() {
        let mut beats: Vec<FrameCount> = (0..10).map(|i| FrameCount(i * 24_000)).collect();
        beats[5] = FrameCount(5 * 24_000 + 4_000); // interval 4 is 28 000, interval 5 is 20 000
        let g = BeatGrid::new(AnalysisKey::parse("k"), beats, 120.0).unwrap();
        assert_eq!(g.suspects(), vec![4, 5]);
    }

    #[test]
    fn beats_before_the_downbeat_are_a_pickup() {
        let g = grid(0, 24_000, 12);
        let s = settings(Some(48_000), 4); // beat 2 is "one"
        assert_eq!(g.bar_beat(2, &s), (1, 1));
        assert_eq!(g.bar_beat(5, &s), (1, 4));
        assert_eq!(g.bar_beat(6, &s), (2, 1));
        assert_eq!(g.bar_beat(1, &s), (0, 4), "the beat before one is the pickup's last beat");
        assert_eq!(g.bar_beat(0, &s), (0, 3));
    }

    #[test]
    fn a_downbeat_outside_the_grid_uses_the_nearest_beat() {
        let g = grid(10_000, 24_000, 8);
        assert_eq!(g.downbeat_index(&settings(Some(1_000_000_000), 4)), 7);
        assert_eq!(g.downbeat_index(&settings(Some(0), 4)), 0);
        assert_eq!(g.downbeat_index(&settings(None, 4)), 0);
        assert_eq!(grid(0, 1, 0).downbeat_index(&settings(Some(5), 4)), 0, "empty grid");
    }

    #[test]
    fn many_pickup_bars_count_down_without_panicking() {
        let g = grid(0, 24_000, 20);
        let s = settings(Some(19 * 24_000), 3);
        assert_eq!(g.bar_beat(0, &s).0, -6);
    }

    #[test]
    fn the_nearest_beat_and_bar() {
        let g = grid(0, 24_000, 12);
        let s = settings(Some(0), 4);
        assert_eq!(g.nearest_beat(FrameCount(30_000)), Some(FrameCount(24_000)));
        assert_eq!(g.nearest_beat(FrameCount(40_000)), Some(FrameCount(48_000)));
        assert_eq!(g.nearest_bar(FrameCount(40_000), &s), Some(FrameCount(0)));
        assert_eq!(g.nearest_bar(FrameCount(60_000), &s), Some(FrameCount(96_000)));
        assert_eq!(grid(0, 1, 0).nearest_beat(FrameCount(3)), None);
    }

    #[test]
    fn the_tempo_at_a_position_is_the_curve_before_it() {
        let g = grid(0, 24_000, 13);
        assert_eq!(g.bpm_at(FrameCount(100_000), RATE), Some(120.0));
        assert_eq!(g.bpm_at(FrameCount(0), RATE), Some(120.0), "before the first point: the first point");
    }

    #[test]
    fn excluding_a_stem_is_part_of_the_settings() {
        let mut s = TempoSettings::default();
        s.excluded.insert(StemId(3));
        assert!(s.excluded.contains(&StemId(3)));
    }
}
```

- [ ] **Step 2: Run the tests to see them fail**

Run: `cargo test -p infamous-domain tempo::`
Expected: FAIL to compile.

- [ ] **Step 3: Implement**

```rust
use std::collections::BTreeSet;

use infamous_units::{FrameCount, SampleRate};

use crate::{CacheKey, StemId};

/// Intervals further than this from the median are suspect (v0.11.0 `SUSPECT_INTERVAL_TOLERANCE`).
pub const SUSPECT_TOLERANCE: f64 = 0.12;
/// Beat intervals per point of the tempo curve.
pub const CURVE_WINDOW: usize = 4;

/// Why a tempo value was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum TempoError {
    /// The factor is not −2…2.
    #[error("the tempo factor {0} is not between −2 and 2")]
    FactorOutOfRange(i8),
    /// The meter is not 2…7 beats per bar.
    #[error("{0} beats per bar is not between 2 and 7")]
    MeterOutOfRange(u8),
    /// The beats are not strictly increasing.
    #[error("the beats are not in order")]
    BeatsNotIncreasing,
    /// The tempo estimate is not a finite number.
    #[error("the tempo estimate is not a finite number")]
    EstimateNotFinite,
}

/// The power of two the tracker's start tempo is scaled by: −2 (÷4) … 2 (×4).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct TempoFactor(i8);

impl TempoFactor {
    /// A factor in range.
    pub fn new(value: i8) -> Result<Self, TempoError> {
        if (-2..=2).contains(&value) { Ok(Self(value)) } else { Err(TempoError::FactorOutOfRange(value)) }
    }
    /// The exponent.
    pub fn value(self) -> i8 { self.0 }
}

/// Beats per bar, 2…7.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct BeatsPerBar(u8);

impl BeatsPerBar {
    /// A meter in range.
    pub fn new(value: u8) -> Result<Self, TempoError> {
        if (2..=7).contains(&value) { Ok(Self(value)) } else { Err(TempoError::MeterOutOfRange(value)) }
    }
    /// The count.
    pub fn value(self) -> u8 { self.0 }
}

impl Default for BeatsPerBar {
    fn default() -> Self { Self(4) }
}

/// What the user decided about the tempo.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TempoSettings {
    /// Stems the tracker does not hear.
    pub excluded: BTreeSet<StemId>,
    /// The ×2 / ÷2 correction.
    pub factor: TempoFactor,
    /// Where bar 1 starts, as a time.
    pub downbeat: Option<FrameCount>,
    /// The meter.
    pub beats_per_bar: BeatsPerBar,
}

/// What a grid was computed from.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AnalysisKey(String);

impl AnalysisKey {
    /// The key of an analysis of `cache_keys` with `factor` by algorithm `algorithm`.
    pub fn new(algorithm: u32, factor: TempoFactor, cache_keys: &[CacheKey]) -> Self {
        let mut keys: Vec<&str> = cache_keys.iter().map(|k| k.0.as_str()).collect();
        keys.sort_unstable();
        let mut text = format!("mir-beats-{algorithm}|f{}", factor.value());
        for k in keys {
            text.push('|');
            text.push_str(k);
        }
        Self(text)
    }
    /// A key as stored.
    pub fn parse(text: &str) -> Self { Self(text.to_owned()) }
    /// The key as text.
    pub fn as_str(&self) -> &str { &self.0 }
}

/// The beats an analysis found, in project frames.
#[derive(Debug, Clone, PartialEq)]
pub struct BeatGrid {
    key: AnalysisKey,
    beats: Vec<FrameCount>,
    estimate_bpm: f64,
}

impl BeatGrid {
    /// A grid; the beats must be strictly increasing, the estimate finite.
    pub fn new(key: AnalysisKey, beats: Vec<FrameCount>, estimate_bpm: f64) -> Result<Self, TempoError> {
        if !estimate_bpm.is_finite() { return Err(TempoError::EstimateNotFinite); }
        if !beats.windows(2).all(|w| w[0] < w[1]) { return Err(TempoError::BeatsNotIncreasing); }
        Ok(Self { key, beats, estimate_bpm })
    }
    /// What it was computed from.
    pub fn key(&self) -> &AnalysisKey { &self.key }
    /// The beats.
    pub fn beats(&self) -> &[FrameCount] { &self.beats }
    /// The tracker's estimate.
    pub fn estimate_bpm(&self) -> f64 { self.estimate_bpm }
    /// No tempo was found.
    pub fn is_empty(&self) -> bool { self.beats.len() < 2 }

    fn intervals(&self) -> Vec<u64> {
        self.beats.windows(2).map(|w| w[1].0 - w[0].0).collect()
    }

    fn median_interval(&self) -> Option<f64> {
        let mut i = self.intervals();
        if i.is_empty() { return None; }
        i.sort_unstable();
        let n = i.len();
        Some(if n % 2 == 1 { i[n / 2] as f64 } else { (i[n / 2 - 1] + i[n / 2]) as f64 / 2.0 })
    }

    /// 60 · rate / median interval.
    pub fn median_bpm(&self, rate: SampleRate) -> Option<f64> {
        self.median_interval().map(|m| 60.0 * f64::from(rate.0) / m)
    }

    /// BPM per window of four intervals, at the window's first beat.
    pub fn curve(&self, rate: SampleRate) -> Vec<(FrameCount, f64)> {
        let intervals = self.intervals();
        intervals
            .chunks_exact(CURVE_WINDOW)
            .enumerate()
            .map(|(w, chunk)| {
                let mean = chunk.iter().sum::<u64>() as f64 / CURVE_WINDOW as f64;
                (self.beats[w * CURVE_WINDOW], 60.0 * f64::from(rate.0) / mean)
            })
            .collect()
    }

    /// The curve's tempo at `frame` (the last point at or before it; the first point before that).
    pub fn bpm_at(&self, frame: FrameCount, rate: SampleRate) -> Option<f64> {
        let curve = self.curve(rate);
        let first = curve.first()?.1;
        Some(curve.iter().take_while(|(at, _)| *at <= frame).last().map_or(first, |(_, bpm)| *bpm))
    }

    /// Indices of the intervals more than 12 % away from the median.
    pub fn suspects(&self) -> Vec<usize> {
        let Some(median) = self.median_interval() else { return Vec::new() };
        self.intervals()
            .iter()
            .enumerate()
            .filter(|(_, i)| ((**i as f64) - median).abs() > SUSPECT_TOLERANCE * median)
            .map(|(n, _)| n)
            .collect()
    }

    /// The beat nearest the downbeat; 0 when unset or empty.
    pub fn downbeat_index(&self, settings: &TempoSettings) -> usize {
        let Some(at) = settings.downbeat else { return 0 };
        self.nearest_index(at).unwrap_or(0)
    }

    fn nearest_index(&self, frame: FrameCount) -> Option<usize> {
        if self.beats.is_empty() { return None; }
        let i = self.beats.partition_point(|b| *b < frame);
        let candidates = [i.checked_sub(1), (i < self.beats.len()).then_some(i)];
        candidates.into_iter().flatten().min_by_key(|j| self.beats[*j].0.abs_diff(frame.0))
    }

    /// Bar and beat of beat `index`: bar 1, beat 1 at the downbeat; earlier beats count down.
    pub fn bar_beat(&self, index: usize, settings: &TempoSettings) -> (i64, u8) {
        let per_bar = i64::from(settings.beats_per_bar.value());
        let offset = index as i64 - self.downbeat_index(settings) as i64;
        let bar = offset.div_euclid(per_bar) + 1;
        let beat = offset.rem_euclid(per_bar) as u8 + 1;
        (bar, beat)
    }

    /// The beat nearest `frame`.
    pub fn nearest_beat(&self, frame: FrameCount) -> Option<FrameCount> {
        self.nearest_index(frame).map(|i| self.beats[i])
    }

    /// The bar start (beat 1) nearest `frame`.
    pub fn nearest_bar(&self, frame: FrameCount, settings: &TempoSettings) -> Option<FrameCount> {
        (0..self.beats.len())
            .filter(|i| self.bar_beat(*i, settings).1 == 1)
            .map(|i| self.beats[i])
            .min_by_key(|b| b.0.abs_diff(frame.0))
    }
}
```

`bar_beat(0)` in `beats_before_the_downbeat_are_a_pickup`: offset −2 → bar `−2 div 4 + 1 = 0`,
beat `(−2 rem 4) + 1 = 3` ✓. `many_pickup_bars…`: downbeat index 19, offset −19, `−19 div 3 = −7`
→ bar −6 ✓. The suspect test: intervals 24 000 except #4 = 28 000 and #5 = 20 000; median 24 000;
16.7 % off both → `[4, 5]` ✓.

Export from `lib.rs`: `pub use tempo::{AnalysisKey, BeatGrid, BeatsPerBar, CURVE_WINDOW, SUSPECT_TOLERANCE, TempoError, TempoFactor, TempoSettings};`

- [ ] **Step 4: Run the tests**

Run: `cargo test -p infamous-domain tempo::`
Expected: PASS (13 tests).

- [ ] **Step 5: Gate and commit**

```sh
mise run rs-check
git add crates/domain
git commit -m "feat(domain): tempo settings, the analysis key and the beat grid with its curve, suspects and bars"
```

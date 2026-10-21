# Task 12 — `application`: `WarpPlan`

> Task 12 of the live warp plan. Read [`shared-constraints.md`](shared-constraints.md) first.
>
> **Depends on:** 3, 9 · **Can run in parallel with:** 8 · **Shared files:** **A** (`lib.rs`), `crates/application/Cargo.toml`

Spec section 3, pure: listening settings + the 6a beat grid → one `WarpMap`, the pitch ratio, the
stretcher kind, and notes. Smoothing goes through `beat-smoothing` (all seven methods; Tasks 4–8
finish them — until then `smoother()` maps the pending ones to the identity, which this task's tests
do not depend on: they use `EveryBeat` and `MovingLine`, or synthetic grids where any method agrees).

**Steady on** (grid with ≥ 8 beats):
1. times in seconds = beats / fs; weights 1.0, and 0.1 for both beats of every suspect interval;
2. smoothed = `beat_smoothing::smooth(method, times, weights, jitter.seconds())`;
3. anchors `a[k]` = smoothed beat `4k` (k = 0, 1, …; a trailing partial group is not an anchor),
   in frames;
4. `rate_k = (a[k+1] − a[k]) / (4 · 60 · fs / (T · speed))`;
5. segments: `(0, rate_0)`, then `(round(a[k]), rate_k)` for k ≥ 1 — the first rate also covers the
   lead-in, the last continues after the last anchor;
6. every rate clamped to `MIN_RATE…MAX_RATE` (`PlanNote::Clamped` when any was);
7. `far_from_median = |T − median| / median > 0.05` with the grid's `median_bpm`.

**Otherwise:** `WarpMap::constant(speed)`; steady on with a too-small or missing grid adds
`PlanNote::NeedsTempo`; a smoothing failure adds `PlanNote::SmoothingFailed(String)` and falls back to
the unsmoothed beats.

**Files:**
- Create: `crates/application/src/warp_plan.rs`
- Modify: `crates/application/src/lib.rs`, `crates/application/Cargo.toml` (`infamous-beat-smoothing.workspace = true`)

**Interfaces:**
- `pub struct WarpPlan { pub map: WarpMap, pub pitch: f64, pub kind: StretcherKind, pub note: Option<PlanNote>, pub far_from_median: bool, pub neutral: bool }` — `Clone, Debug, PartialEq`
- `pub enum PlanNote { NeedsTempo, Clamped, SmoothingFailed(String) }`
- `pub fn plan_warp(settings: &PracticeSettings, grid: Option<&BeatGrid>, sample_rate: SampleRate) -> WarpPlan`
- `pub fn smoothing_method(m: SmoothingMethod) -> infamous_beat_smoothing::Method`
- `pub const MIN_STEADY_BEATS: usize = 8`

- [ ] **Step 1: Write the failing tests** (`warp_plan.rs`):

```rust
#[cfg(test)]
mod tests {
    use infamous_domain::{AnalysisKey, BeatGrid, PracticeSettings, Semitones, SmoothingMethod, Speed, SteadyTempo};
    use infamous_units::{FrameCount, SampleRate};

    use super::*;

    const FS: SampleRate = SampleRate(48_000);

    fn grid(intervals: impl Iterator<Item = u64>) -> BeatGrid {
        let mut at = 24_000;
        let mut beats = vec![FrameCount(at)];
        for i in intervals {
            at += i;
            beats.push(FrameCount(at));
        }
        BeatGrid::new(AnalysisKey::parse("k"), beats, 120.0).unwrap()
    }

    fn steady(target: f64, speed: f64, method: SmoothingMethod) -> PracticeSettings {
        PracticeSettings {
            speed: Speed::new(speed).unwrap(),
            steady: Some(SteadyTempo::new(target).unwrap()),
            smoothing: method,
            ..PracticeSettings::default()
        }
    }

    #[test]
    fn neutral_settings_plan_the_identity() {
        let p = plan_warp(&PracticeSettings::default(), None, FS);
        assert!(p.neutral && p.map.is_identity() && p.pitch == 1.0 && p.note.is_none());
    }

    #[test]
    fn speed_alone_is_one_constant_rate_and_transpose_is_the_pitch() {
        let s = PracticeSettings { speed: Speed::new(0.8).unwrap(), transpose: Semitones::new(12).unwrap(), ..PracticeSettings::default() };
        let p = plan_warp(&s, None, FS);
        assert_eq!(p.map.segments(), &[(FrameCount(0), 0.8)]);
        assert!((p.pitch - 2.0).abs() < 1e-12);
        assert!(!p.neutral);
    }

    #[test]
    fn a_constant_tempo_at_its_own_target_is_rate_one_everywhere() {
        let g = grid(std::iter::repeat(24_000).take(63)); // 120 BPM exactly
        let p = plan_warp(&steady(120.0, 1.0, SmoothingMethod::EveryBeat), Some(&g), FS);
        assert!(p.map.segments().iter().all(|(_, r)| (r - 1.0).abs() < 1e-9));
        assert!(!p.far_from_median);
    }

    #[test]
    fn a_drifting_band_comes_out_at_the_target() {
        // 118 → 127 BPM over 128 beats.
        let intervals = (0..127).map(|i| (60.0 * 48_000.0 / (118.0 + 9.0 * i as f64 / 126.0)).round() as u64);
        let g = grid(intervals);
        let p = plan_warp(&steady(122.0, 1.0, SmoothingMethod::EveryBeat), Some(&g), FS);
        // Every 4-beat group must now last 4 · 60/122 s of output.
        let want = 4.0 * 60.0 * 48_000.0 / 122.0;
        for k in 0..30 {
            let from = g.beats()[4 * k];
            let to = g.beats()[4 * k + 4];
            let out = p.map.output_len(from, to);
            assert!((out - want).abs() < 2.0, "group {k}: {out} vs {want}");
        }
    }

    #[test]
    fn speed_scales_the_steady_tempo() {
        let g = grid(std::iter::repeat(24_000).take(63));
        let p = plan_warp(&steady(120.0, 0.5, SmoothingMethod::EveryBeat), Some(&g), FS);
        assert!(p.map.segments().iter().all(|(_, r)| (r - 0.5).abs() < 1e-9));
    }

    #[test]
    fn steady_without_a_grid_plays_unwarped_and_says_why() {
        let p = plan_warp(&steady(120.0, 0.8, SmoothingMethod::Spline), None, FS);
        assert_eq!(p.note, Some(PlanNote::NeedsTempo));
        assert_eq!(p.map.segments(), &[(FrameCount(0), 0.8)]);
        let tiny = grid(std::iter::repeat(24_000).take(5));
        assert_eq!(plan_warp(&steady(120.0, 1.0, SmoothingMethod::Spline), Some(&tiny), FS).note, Some(PlanNote::NeedsTempo));
    }

    #[test]
    fn extreme_settings_are_clamped_and_noted() {
        let g = grid(std::iter::repeat(24_000).take(63)); // 120 BPM
        let p = plan_warp(&steady(40.0, 0.5, SmoothingMethod::EveryBeat), Some(&g), FS);
        assert_eq!(p.note, Some(PlanNote::Clamped));
        assert!(p.map.segments().iter().all(|(_, r)| *r >= MIN_RATE && *r <= MAX_RATE));
        assert!(p.far_from_median);
    }

    #[test]
    fn suspect_beats_are_weighted_down_for_the_smoother() {
        let mut intervals: Vec<u64> = vec![24_000; 63];
        intervals[30] = 30_000;
        intervals[31] = 18_000; // a slip: one beat 6 000 frames late
        let g = grid(intervals.into_iter());
        assert_eq!(beat_weights(&g)[31], 0.1);
        assert_eq!(beat_weights(&g)[10], 1.0);
    }

    #[test]
    fn a_long_grid_plans_quickly() {
        let g = grid(std::iter::repeat(24_000).take(20_000));
        let start = std::time::Instant::now();
        plan_warp(&steady(118.0, 1.0, SmoothingMethod::MovingLine), Some(&g), FS);
        assert!(start.elapsed().as_millis() < 200, "{:?}", start.elapsed());
    }
}
```

(`beat_weights(&BeatGrid) -> Vec<f64>` is a `pub(crate)` helper of the module.)

- [ ] **Step 2: Run them to see them fail** — `cargo test -p infamous-application warp_plan`; FAIL to compile.

- [ ] **Step 3: Implement**

```rust
//! Listening settings and the beat grid → the warp map all stems share (spec section 3).

use infamous_beat_smoothing as smoothing;
use infamous_domain::{BeatGrid, MAX_RATE, MIN_RATE, PracticeSettings, SmoothingMethod, StretcherKind, WarpMap};
use infamous_units::{FrameCount, SampleRate};

/// Steady tempo needs at least this many beats.
pub const MIN_STEADY_BEATS: usize = 8;

/// Why a plan is not what was asked for.
#[derive(Debug, Clone, PartialEq)]
pub enum PlanNote {
    /// Steady tempo was asked for, but there is no usable beat grid.
    NeedsTempo,
    /// A rate was outside 0.25…4 and was clamped.
    Clamped,
    /// The smoother failed; the raw beats were used.
    SmoothingFailed(String),
}

/// What the engine plays.
#[derive(Debug, Clone, PartialEq)]
pub struct WarpPlan {
    /// The map all stems share.
    pub map: WarpMap,
    /// The pitch ratio (transpose).
    pub pitch: f64,
    /// The stretcher to use.
    pub kind: StretcherKind,
    /// Why the plan differs from the request, if it does.
    pub note: Option<PlanNote>,
    /// The steady target is more than 5 % from the median tempo.
    pub far_from_median: bool,
    /// Nothing is stretched: the engine bypasses the warp.
    pub neutral: bool,
}

/// The beat-smoothing method of a domain method.
pub fn smoothing_method(m: SmoothingMethod) -> smoothing::Method {
    match m {
        SmoothingMethod::Spline => smoothing::Method::Spline,
        SmoothingMethod::WhittakerEilers => smoothing::Method::WhittakerEilers,
        SmoothingMethod::Lowess => smoothing::Method::Lowess,
        SmoothingMethod::SavitzkyGolay => smoothing::Method::SavitzkyGolay,
        SmoothingMethod::Kalman => smoothing::Method::Kalman,
        SmoothingMethod::MovingLine => smoothing::Method::MovingLine,
        SmoothingMethod::EveryBeat => smoothing::Method::EveryBeat,
    }
}

/// 1.0 per beat, 0.1 for both beats of every suspect interval.
pub(crate) fn beat_weights(grid: &BeatGrid) -> Vec<f64> {
    let mut w = vec![1.0; grid.beats().len()];
    for i in grid.suspects() {
        w[i] = 0.1;
        if i + 1 < w.len() { w[i + 1] = 0.1; }
    }
    w
}

/// The plan for `settings` over `grid`.
pub fn plan_warp(settings: &PracticeSettings, grid: Option<&BeatGrid>, sample_rate: SampleRate) -> WarpPlan {
    let speed = settings.speed.value();
    let fs = f64::from(sample_rate.0);
    let mut plan = WarpPlan {
        map: WarpMap::constant(speed).unwrap_or_else(|_| WarpMap::identity()),
        pitch: settings.transpose.pitch_ratio(),
        kind: settings.stretcher,
        note: None,
        far_from_median: false,
        neutral: settings.is_neutral(),
    };
    let Some(steady) = settings.steady else { return plan };
    let Some(grid) = grid.filter(|g| g.beats().len() >= MIN_STEADY_BEATS) else {
        plan.note = Some(PlanNote::NeedsTempo);
        return plan;
    };
    let target = steady.target_bpm();
    if let Some(median) = grid.median_bpm(sample_rate) {
        plan.far_from_median = ((target - median) / median).abs() > 0.05;
    }
    let times: Vec<f64> = grid.beats().iter().map(|b| b.0 as f64 / fs).collect();
    let smoothed = match smoothing::smooth(smoothing_method(settings.smoothing), &times, &beat_weights(grid), settings.jitter.seconds()) {
        Ok(s) => s,
        Err(e) => {
            plan.note = Some(PlanNote::SmoothingFailed(e.to_string()));
            times.clone()
        }
    };
    let anchors: Vec<f64> = smoothed.iter().step_by(4).map(|t| t * fs).collect();
    let group_out = 4.0 * 60.0 * fs / (target * speed);
    let mut segments = Vec::with_capacity(anchors.len());
    let mut clamped = false;
    for k in 0..anchors.len().saturating_sub(1) {
        let raw = (anchors[k + 1] - anchors[k]) / group_out;
        let rate = raw.clamp(MIN_RATE, MAX_RATE);
        clamped |= rate != raw;
        let start = if k == 0 { 0 } else { anchors[k].round().max(0.0) as u64 };
        if segments.last().is_none_or(|(s, _): &(FrameCount, f64)| start > s.0) {
            segments.push((FrameCount(start), rate));
        }
    }
    if let Ok(map) = WarpMap::new(segments) {
        plan.map = map;
    }
    if clamped && plan.note.is_none() {
        plan.note = Some(PlanNote::Clamped);
    }
    plan
}
```

(`is_none_or` needs Rust ≥ 1.82 — fine on 1.99.)

Check `a_drifting_band_comes_out_at_the_target`: with `EveryBeat` the anchors are the raw beats, so
each 4-beat group's source span divided by its rate is exactly `group_out` (up to the rounding of the
segment start, < 2 frames).

- [ ] **Step 4: Run the tests** — `cargo test -p infamous-application --features fakes warp_plan --release`; PASS.

- [ ] **Step 5: Gate and commit**

```sh
mise run rs-check
git add crates/application
git commit -m "feat(application): the warp plan — smoothed beats, anchors every four beats, one map for all stems"
```

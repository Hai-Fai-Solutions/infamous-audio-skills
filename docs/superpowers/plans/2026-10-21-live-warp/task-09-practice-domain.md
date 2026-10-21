# Task 9 — `domain`: listening settings and the `WarpMap`

> Task 9 of the live warp plan. Read [`shared-constraints.md`](shared-constraints.md) first.
>
> **Depends on:** 0 · **Can run in parallel with:** 1, 2, 3 · **Shared files:** `crates/domain/src/lib.rs`

The value types of spec section 2: the listening settings with their ranges and defaults, and the
`WarpMap` — source frames per output frame, piecewise constant over source time, shared by all
stems. (The per-stem `TimeMap` of `transport.rs` is untouched: it stays the identity.)

**Files:**
- Create: `crates/domain/src/practice.rs`, `crates/domain/src/warp_map.rs`
- Modify: `crates/domain/src/lib.rs`

**Interfaces** (re-exported from `infamous_domain`):
- `Speed` — `new(f64) -> Result<Speed, PracticeError>` (0.50…1.50), `value()`, `Default` = 1.0
- `SteadyTempo { target_bpm }` — `new(f64) -> Result<SteadyTempo, PracticeError>` (40…240), `target_bpm()`
- `Semitones` — `new(i8) -> Result<Semitones, PracticeError>` (−12…12), `value()`, `pitch_ratio() -> f64` (= 2^(st/12)), `Default` = 0
- `SmoothingMethod::{Spline, WhittakerEilers, Lowess, SavitzkyGolay, Kalman, MovingLine, EveryBeat}` — `Default` = `Spline`; `name() -> &'static str` (`"spline"`, `"whittaker-eilers"`, `"lowess"`, `"savitzky-golay"`, `"kalman"`, `"moving-line"`, `"every-beat"`); `parse(&str) -> Option<Self>`
- `JitterTolerance` — `new(u8) -> Result<JitterTolerance, PracticeError>` (5…30 ms), `seconds() -> f64`, `Default` = 12
- `StretcherKind::{Signalsmith, Bungee}` — `Default` = `Signalsmith` (Task 1's verdict may change this), `name()`, `parse()`
- `PracticeSettings { pub speed, pub steady: Option<SteadyTempo>, pub transpose: Semitones, pub smoothing: SmoothingMethod, pub jitter: JitterTolerance, pub stretcher: StretcherKind }` — `Default`, `is_neutral()`
- `PracticeError::{SpeedOutOfRange, TargetOutOfRange, TransposeOutOfRange, JitterOutOfRange}` (each carries the refused value)
- `WarpMap` — `identity()`, `constant(rate: f64) -> Result<WarpMap, WarpError>`, `new(segments: Vec<(FrameCount, f64)>) -> Result<WarpMap, WarpError>`, `segments()`, `rate_at(FrameCount) -> f64`, `output_len(from: FrameCount, to: FrameCount) -> f64`, `source_after(from: FrameCount, output_frames: f64) -> f64`, `is_identity()`
- `WarpError::{Empty, FirstNotAtZero, StartsNotIncreasing, RateOutOfRange(f64)}`
- `pub const MIN_RATE: f64 = 0.25`, `pub const MAX_RATE: f64 = 4.0`

- [ ] **Step 1: Write the failing tests**

`practice.rs`:

```rust
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ranges_are_checked() {
        assert!(Speed::new(0.5).is_ok() && Speed::new(1.5).is_ok());
        assert_eq!(Speed::new(0.49), Err(PracticeError::SpeedOutOfRange(0.49)));
        assert_eq!(Speed::new(f64::NAN).is_err(), true);
        assert!(SteadyTempo::new(40.0).is_ok() && SteadyTempo::new(240.0).is_ok());
        assert!(SteadyTempo::new(241.0).is_err());
        assert!(Semitones::new(-12).is_ok() && Semitones::new(13).is_err());
        assert!(JitterTolerance::new(5).is_ok() && JitterTolerance::new(31).is_err());
    }

    #[test]
    fn the_defaults_are_neutral() {
        let p = PracticeSettings::default();
        assert!(p.is_neutral());
        assert_eq!((p.smoothing, p.stretcher, p.jitter.seconds()), (SmoothingMethod::Spline, StretcherKind::Signalsmith, 0.012));
    }

    #[test]
    fn method_and_kind_do_not_make_settings_audible() {
        let p = PracticeSettings { smoothing: SmoothingMethod::Kalman, stretcher: StretcherKind::Bungee, ..PracticeSettings::default() };
        assert!(p.is_neutral());
        let slower = PracticeSettings { speed: Speed::new(0.8).unwrap(), ..PracticeSettings::default() };
        assert!(!slower.is_neutral());
    }

    #[test]
    fn a_semitone_up_is_the_twelfth_root_of_two() {
        assert!((Semitones::new(12).unwrap().pitch_ratio() - 2.0).abs() < 1e-12);
        assert!((Semitones::new(3).unwrap().pitch_ratio() - 2.0_f64.powf(0.25)).abs() < 1e-12);
    }

    #[test]
    fn names_round_trip() {
        for m in [SmoothingMethod::Spline, SmoothingMethod::WhittakerEilers, SmoothingMethod::Lowess, SmoothingMethod::SavitzkyGolay, SmoothingMethod::Kalman, SmoothingMethod::MovingLine, SmoothingMethod::EveryBeat] {
            assert_eq!(SmoothingMethod::parse(m.name()), Some(m));
        }
        assert_eq!(StretcherKind::parse("bungee"), Some(StretcherKind::Bungee));
        assert_eq!(SmoothingMethod::parse("csaps"), None);
    }
}
```

`warp_map.rs`:

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use infamous_units::FrameCount;

    #[test]
    fn the_identity_and_a_constant_rate() {
        assert!(WarpMap::identity().is_identity());
        let m = WarpMap::constant(0.8).unwrap();
        assert_eq!(m.rate_at(FrameCount(12_345)), 0.8);
        assert!((m.output_len(FrameCount(0), FrameCount(48_000)) - 60_000.0).abs() < 1e-9, "48 000 source frames at 0.8 take 60 000");
        assert!((m.source_after(FrameCount(0), 60_000.0) - 48_000.0).abs() < 1e-9);
    }

    #[test]
    fn piecewise_integrals_both_ways() {
        let m = WarpMap::new(vec![(FrameCount(0), 1.0), (FrameCount(1_000), 0.5), (FrameCount(2_000), 2.0)]).unwrap();
        assert_eq!(m.rate_at(FrameCount(1_500)), 0.5);
        // 0..1000 at 1.0 = 1000 out; 1000..2000 at 0.5 = 2000 out; 2000..2400 at 2.0 = 200 out.
        assert!((m.output_len(FrameCount(0), FrameCount(2_400)) - 3_200.0).abs() < 1e-9);
        assert!((m.source_after(FrameCount(500), 2_700.0) - 2_400.0).abs() < 1e-9, "500 out to 1000, 2000 out to 2000, 200 out at 2.0 to 2400");
    }

    #[test]
    fn bad_maps_are_refused() {
        assert_eq!(WarpMap::new(vec![]), Err(WarpError::Empty));
        assert_eq!(WarpMap::new(vec![(FrameCount(5), 1.0)]), Err(WarpError::FirstNotAtZero));
        assert_eq!(WarpMap::new(vec![(FrameCount(0), 1.0), (FrameCount(0), 1.0)]), Err(WarpError::StartsNotIncreasing));
        assert_eq!(WarpMap::new(vec![(FrameCount(0), 5.0)]), Err(WarpError::RateOutOfRange(5.0)));
        assert!(WarpMap::new(vec![(FrameCount(0), f64::NAN)]).is_err());
    }

    #[test]
    fn time_map_integrals_never_overflow() {
        let m = WarpMap::constant(0.25).unwrap();
        let three_hours = FrameCount(48_000 * 3 * 3_600);
        let out = m.output_len(FrameCount(0), three_hours);
        assert!(out.is_finite() && (out - 4.0 * three_hours.0 as f64).abs() < 1.0);
        assert!(m.output_len(three_hours, FrameCount(0)) == 0.0, "a reversed range is empty");
    }
}
```

- [ ] **Step 2: Run them to see them fail** — `cargo test -p infamous-domain practice:: warp_map::`; FAIL to compile.

- [ ] **Step 3: Implement**

`practice.rs`: newtypes with private fields, `new` checking `is_finite()` and the range, the enum
`name`/`parse` tables, `PracticeSettings::is_neutral()` =
`speed.value() == 1.0 && steady.is_none() && transpose.value() == 0`.

`warp_map.rs`:

```rust
/// Source frames per output frame, piecewise constant over source time; shared by all stems.
#[derive(Debug, Clone, PartialEq)]
pub struct WarpMap {
    segments: Vec<(FrameCount, f64)>,
}

impl WarpMap {
    /// Plays the source as it is.
    pub fn identity() -> Self { Self { segments: vec![(FrameCount(0), 1.0)] } }

    /// One rate everywhere.
    pub fn constant(rate: f64) -> Result<Self, WarpError> { Self::new(vec![(FrameCount(0), rate)]) }

    /// A map from segments (source start, rate); the first starts at 0.
    pub fn new(segments: Vec<(FrameCount, f64)>) -> Result<Self, WarpError> {
        let first = segments.first().ok_or(WarpError::Empty)?;
        if first.0 != FrameCount(0) { return Err(WarpError::FirstNotAtZero); }
        if !segments.windows(2).all(|w| w[0].0 < w[1].0) { return Err(WarpError::StartsNotIncreasing); }
        if let Some((_, r)) = segments.iter().find(|(_, r)| !r.is_finite() || *r < MIN_RATE || *r > MAX_RATE) {
            return Err(WarpError::RateOutOfRange(*r));
        }
        Ok(Self { segments })
    }

    /// The segments.
    pub fn segments(&self) -> &[(FrameCount, f64)] { &self.segments }

    /// No warp at all.
    pub fn is_identity(&self) -> bool { self.segments.len() == 1 && self.segments[0].1 == 1.0 }

    fn index_at(&self, source: FrameCount) -> usize {
        self.segments.partition_point(|(start, _)| *start <= source).saturating_sub(1)
    }

    /// The rate at `source`.
    pub fn rate_at(&self, source: FrameCount) -> f64 { self.segments[self.index_at(source)].1 }

    /// Output frames that source `[from, to)` takes; 0 for a reversed range.
    pub fn output_len(&self, from: FrameCount, to: FrameCount) -> f64 {
        if to <= from { return 0.0; }
        let mut total = 0.0;
        let mut at = from.0;
        let mut i = self.index_at(from);
        while at < to.0 {
            let end = self.segments.get(i + 1).map_or(to.0, |s| s.0 .0.min(to.0));
            total += (end - at) as f64 / self.segments[i].1;
            at = end;
            i += 1;
        }
        total
    }

    /// The source position after `output_frames` output frames from `from` (fractional).
    pub fn source_after(&self, from: FrameCount, output_frames: f64) -> f64 {
        let mut left = output_frames.max(0.0);
        let mut at = from.0 as f64;
        let mut i = self.index_at(from);
        loop {
            let rate = self.segments[i].1;
            let Some(next) = self.segments.get(i + 1).map(|s| s.0 .0 as f64) else { return at + left * rate };
            let room = (next - at) / rate;
            if left <= room { return at + left * rate; }
            left -= room;
            at = next;
            i += 1;
        }
    }
}
```

Export both modules' items from `lib.rs`.

- [ ] **Step 4: Run the tests** — `cargo test -p infamous-domain`; PASS.

- [ ] **Step 5: Gate and commit**

```sh
mise run rs-check
git add crates/domain
git commit -m "feat(domain): listening settings and the warp map shared by all stems"
```

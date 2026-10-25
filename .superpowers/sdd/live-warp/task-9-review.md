# Live Warp (sub-project 6b) — Task 9 review: `domain` listening settings and the `WarpMap`

Commit reviewed: `26349c7` (range `6fa5de8..26349c7`), worktree `lw-09`.
Inputs: the task-09 brief, shared-constraints.md, spec §2 (`2026-10-21-live-warp-design.md`), the implementer report.

## Verdicts

- **Spec compliance: ✅.** Every interface and value in the brief is there: names, signatures, ranges, defaults, `name()` strings, error variants, `MIN_RATE`/`MAX_RATE` and the re-exports. The `WarpMap` body matches the brief's code line for line. The deviations the report lists are all fine: `assert!` instead of `assert_eq!(…, true)`, rustfmt's `s.0.0`, an extra signalsmith parse assertion, and `Copy`/`PartialEq`/`Default` derived on `PracticeSettings`.
- **Quality: approved.** No Critical findings. The one Important finding is a missing accessor that costs one line. It can go in here or in Task 11, which is where it is first needed.

`cargo test -p infamous-domain`: 85 passed, 9 of them new.

## What I checked

I ran a separate probe crate in the scratchpad, without touching the worktree:

- Rates 0.25 and 4.0 are accepted. 0.2499, `inf` and NaN are refused with `RateOutOfRange`. Starts that go down (`0, 10, 5`) give `StartsNotIncreasing`.
- Segments are half-open: on the map `[(0,1),(1000,0.3),(2000,4)]`, `rate_at(999)=1`, `rate_at(1000)=0.3`, `rate_at(1999)=0.3` and `rate_at(u64::MAX)=4`.
- `index_at` cannot saturate, because the first segment always starts at 0.
- `output_len` and `source_after` are inverses to within about 1 ulp, both mid-segment and across edges. Example: `source_after(0, output_len(0,2000))` gives `2000.0000000000018`.
- `output_len(0, u64::MAX)` is finite (4.6e18), with no integer overflow. `end > at` always holds, so `end - at` cannot underflow.
- `source_after` maps NaN and negative output lengths to `from` (because `f64::max` ignores NaN) and `+inf` to `inf`. It neither panics nor loops forever.
- Speed refuses `inf`, `-0.0` and `1.5000000001`. SteadyTempo refuses NaN and 39.999. Semitones refuses `i8::MIN`. JitterTolerance refuses 4 and gives 0.030 s at 30 ms. The default jitter is exactly 0.012.

## Findings

1. **Important — `crates/domain/src/practice.rs:153-169`: `JitterTolerance` has no way to read back its milliseconds.**
   - The only accessor is `seconds()`.
   - Task 11 saves `jitter_ms: u8` (format 4), and Task 20's slider works in whole ms (`PracticeMsg::Jitter(u8)`).
   - Without an accessor, both have to compute `(seconds() * 1000.0).round() as u8`, a lossy float round trip on a type that holds a `u8`.
   - Fix: add `pub fn milliseconds(self) -> u8`, the same shape as `TempoFactor::value()` and `BeatsPerBar::value()` in `tempo.rs`.
   - The brief left this accessor out. Per shared-constraints, the next task to need it would otherwise have to change `practice.rs`.
2. **Minor — the tests in `crates/domain/src/warp_map.rs:128-187` only cover the happy path at the edges.**
   - Not covered:
     - `rate_at` exactly at a segment start (`1000 → 0.5`, `999 → 1.0`)
     - acceptance at the bounds `MIN_RATE`/`MAX_RATE`, and refusal of `inf`
     - starts that go down, not just equal ones
     - `output_len` over a range that starts and ends inside one segment
     - the round trip `source_after(from, output_len(from, to)) ≈ to` across several segments
     - `is_identity()` being false for `constant(0.8)`
   - The code is correct on all of these (probe above), but nothing pins them.
   - `time_map_integrals_never_overflow` (from the brief) checks only a single segment, and f64 cannot overflow there anyway. A multi-segment map up to `u64::MAX` would test more.
3. **Minor — `crates/domain/src/practice.rs:225-235`: the range tests check only one side of each range.**
   - `Speed` has no test above 1.5 and none for `inf`.
   - `SteadyTempo` has no test below 40 and none for NaN.
   - `Semitones` has no test for accepting 12 or refusing −13.
   - `JitterTolerance` has no test for accepting 30 or refusing 4.
   - `pitch_ratio` has no negative case (−12 → 0.5).
   - The NaN case asserts only `is_err()`. That is unavoidable, because the NaN payload makes `PartialEq` fail; a `matches!` would at least pin the variant.
4. **Minor — `crates/domain/src/warp_map.rs:103-104`: the doc of `source_after` does not say what happens to NaN, negative or infinite `output_frames`.**
   - Today NaN and negative values both give `from` silently, and `inf` gives `inf`.
   - The doc should state this, for example "negative or NaN counts as 0".
   - Task 17/18 callers should know that an infinite result is possible.
5. **Minor — `crates/domain/src/warp_map.rs:70-73`: `is_identity()` is structural.**
   - A map with several segments that are all at 1.0 reports false.
   - That is fine as long as bypass keys on `PracticeSettings::is_neutral()` / `WarpPlan.neutral`, as Task 17 does, and not on this.
   - Task 12's neutral path builds `WarpMap::identity()`, so its test holds.
   - A word in the doc ("exactly the identity map") would stop someone using it as the bypass test.
6. **Minor — `crates/domain/src/practice.rs:189-193` vs `:115-123`: the two enums list their variants differently.**
   - `SmoothingMethod` keeps an `ALL` table. `StretcherKind::parse` builds its own inline array.
   - The `names_round_trip` test copies the seven variants by hand instead of using `ALL`.
   - Task 20 cycles a `Selector` over the seven names. Making `ALL` `pub` (on both enums) would serve that and the test, so the list is not kept in three places.
7. **Minor — spec divergence: the spec (§2, line 65) writes `SteadyTempo { pub target_bpm: f64 }`.**
   - The brief and the code use a private field plus `new` and `target_bpm()`.
   - The code is right: a public field would bypass the 40…240 check.
   - The spec line should be updated (or noted) when the plan is merged, so the two do not disagree.
8. **Minor — `crates/domain/src/practice.rs:29,57`: `is_finite()` is redundant.**
   - `(a..=b).contains(&x)` is already false for NaN and ±inf.
   - The check is harmless and matches what the brief asked for, so no change is needed.
   - I mention it only so nobody reads it as covering a case the range check misses.

No clippy issues. Comment density and phrasing match `tempo.rs`/`transport.rs`: a doc line on every pub item, error messages that name the range, `thiserror` derives, and no comments inside the logic. The re-exports in `lib.rs` are sorted the way rustfmt sorts them.

# Task 6 report: `domain` tempo settings, analysis key, beat grid (sub-project 6a)

Status: DONE
Branch: feat/tempo-analysis-task-06 (worktree ta-06)
Commit: f327dc6 feat(domain): tempo settings, the analysis key and the beat grid with its curve, suspects and bars

## RED

Command: `cargo test -p infamous-domain tempo::` (after adding `mod tempo;` to lib.rs and the test-only tempo.rs)

Output (tail):
```
error[E0433]: cannot find type `BeatGrid` in this scope
  --> crates/domain/src/tempo.rs:48:20
error[E0433]: cannot find type `TempoError` in this scope
...
error[E0433]: cannot find type `AnalysisKey` in this scope
error[E0433]: cannot find type `TempoSettings` in this scope
Some errors have detailed explanations: E0422, E0425, E0433.
error: could not compile `infamous-domain` (lib test) due to 31 previous errors; 1 warning emitted
```

## GREEN

Command: `cargo test -p infamous-domain tempo::`

```
running 13 tests
test tempo::tests::a_downbeat_outside_the_grid_uses_the_nearest_beat ... ok
test tempo::tests::a_grid_refuses_beats_out_of_order_and_a_bad_estimate ... ok
test tempo::tests::an_interval_twelve_percent_off_the_median_is_suspect ... ok
test tempo::tests::excluding_a_stem_is_part_of_the_settings ... ok
test tempo::tests::beats_before_the_downbeat_are_a_pickup ... ok
test tempo::tests::many_pickup_bars_count_down_without_panicking ... ok
test tempo::tests::median_and_curve_need_two_beats ... ok
test tempo::tests::the_curve_has_one_point_per_window_of_four_intervals ... ok
test tempo::tests::the_key_does_not_depend_on_the_order_of_the_stems ... ok
test tempo::tests::the_median_tempo_follows_the_intervals ... ok
test tempo::tests::the_nearest_beat_and_bar ... ok
test tempo::tests::the_ranges_are_checked ... ok
test tempo::tests::the_tempo_at_a_position_is_the_curve_before_it ... ok

test result: ok. 13 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
```

Clippy: `cargo clippy -p infamous-domain --all-targets --all-features -- -D warnings` clean after one fix (see concerns).

Gate: `mise run rs-check` exit 0 (run under bash; fmt, clippy, workspace tests, arch-check, cargo deny, ui-kit-headless all passed).

## Files changed

- `crates/domain/src/tempo.rs` (new): TempoError, TempoFactor, BeatsPerBar, TempoSettings, AnalysisKey, BeatGrid, SUSPECT_TOLERANCE, CURVE_WINDOW, plus the task's test module verbatim.
- `crates/domain/src/lib.rs`: `mod tempo;` and the `pub use tempo::{...}` re-export.

## Concerns and deviations

- Names checked against the real code: `StemId(pub u32)` and `CacheKey(pub String)` exist in `crates/domain/src/stem.rs` with the derives the task needs (`Ord`/`Hash` for `BTreeSet`). No renames were needed.
- `curve()` uses `slice::as_chunks::<CURVE_WINDOW>()` instead of the task's `chunks_exact`, because clippy 1.99 (`chunks_exact_to_as_chunks`, denied via `clippy::all`) rejects a constant chunk size with `chunks_exact`. Behaviour is identical.
- Error message for the factor uses ASCII `-2 and 2` rather than the task's `−2` (Unicode minus), to keep the message plain ASCII. No test asserts on the text.
- `cargo deny` prints two pre-existing duplicate-crate warnings (`windows_aarch64_msvc`, `windows_aarch64_gnullvm`) that are not from this change; the check passes.
- Nothing else touched. No subagents used.

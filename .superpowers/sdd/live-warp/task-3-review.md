# Live warp (sub-project 6b): Task 3 review, `beat-smoothing` core

Sub-project: **6b, live warp**. Task 3: crate, trait, calibration, Every beat, Moving line, shared suite.
Reviewed: `d604618..b3c7e73` in `infamous-audio-skills-wt/lw-03` (read-only).
Verified: `cargo test --release -p infamous-beat-smoothing` (10 unit + 8 suite pass), debug suite
(pass, 0.58 s for the 40k test alone), `cargo xtask arch-check` ok. Mutation runs were done on a
scratch copy of the crate (12 mutants, results below).

## Verdict

- **Spec compliance: ✅.** Every interface in the brief is there, with the brief's names and order
  (`Method` + `ALL`, `BeatSmoother`, `smoother`, `smooth` with checks in the order the brief gives,
  `SmoothError`, `MIN_BEATS = 4`, `rms`/`bisect`/`best_odd_window`/`make_increasing`). Every beat is
  the identity. Moving line is a least-squares line over a clipped window chosen by `best_odd_window(…, 65, …)`.
  The xtask layer is in place. The deviations (next_up fallback, bisect clamps, centre-relative sums,
  a 40k test in place of the 20k one, extra bad-input cases) all make the code stronger and the report
  lists them. One small surface difference: `calibrate` is a private module re-exported at the root,
  so the path is `infamous_beat_smoothing::rms`, not `calibrate::rms`. Tasks 4–8 are inside the crate
  and use `crate::calibrate::…`, and no later task uses it from outside, so this is fine.
- **Quality: not approved yet. Small, targeted fixes.** The code itself is correct and clean. The
  problems are in the *frame*: the shared suite cannot catch several kinds of bad method that Tasks
  4–8 could ship, and the guards the frame promises have no tests. Fix these before 4–8 build on it.

## Mutation results (scratch copy)

| Mutant | Caught by |
|---|---|
| `make_increasing`: `<=` → `<` | unit tests ✔ |
| `make_increasing`: no `next_up` fallback | unit test (1e17) ✔ |
| Moving line always window 3 / always 65 / one-sided forward window | suite drift test ✔ |
| Moving line `h = w` (doubled) | `the_window_grows_with_sigma` ✔ |
| Moving line slope forced to 0 | three unit tests ✔ |
| `MovingLine` arm → `EveryBeat` | suite drift test ✔ |
| Method collapses the last beat onto the one before | **only** Moving line's own unit test. The suite misses it ✘ |
| Method puts beat 0 five seconds early (still increasing) | **only** Moving line's own unit test. The suite misses it ✘ |
| `make_increasing(&mut out)` removed from `smooth()` | **nothing** ✘ |
| `out.len() != times.len()` guard removed | **nothing** ✘ |

## Findings

### Critical

None.

### Important

1. **The shared suite is blind at the edges and to a method's own ordering.**
   `tests/suite.rs:44` judges only beats 5..195 ("edges are judged by their own tests"). Moving line
   has such a test, but the frame does not make Tasks 4–8 write one. `tests/suite.rs:67-75`
   (`every_output_is_strictly_increasing…`) goes through `smooth()`, which runs `make_increasing`
   on the result first, so the test is a tautology: a method that reverses or collapses beats is
   silently patched and still passes. Both edge mutants above pass the whole suite. Add two
   method-agnostic suite tests over `CASES`:
   - `a_straight_line_is_kept_by_every_method`: a noise-free constant-tempo grid (and the same at a
     1e4 s offset) comes back within ~1e-6 at **every** beat, edges included. Every planned method
     (spline, WE order 2, LOWESS, SG quadratic, constant-tempo Kalman, line) is exact on a line, so
     the bound is fair, and it is the idempotence check the frame lacks.
   - `every_method_is_increasing_before_the_repair`: call `smoother(m).smooth(..)` directly on
     `drift`/`slips` and assert the raw output is strictly increasing and has the input's length.
     `smoother` is already public. Also bound the edge error on the drift, e.g. the full-range
     `max_abs` ≤ about 2× the interior limit.
2. **The frame's guarantees have no tests** (`src/lib.rs:113-119`). Removing `make_increasing(&mut out)`
   or the length/finiteness guard leaves every test green, because neither existing method ever
   triggers them. Move the post-processing into a private
   `fn finish(method, n, out: Vec<f64>) -> Result<Vec<f64>, SmoothError>` and unit-test it: wrong
   length → `Failed`, NaN → `Failed`, `[1, 1, 0.5, 2]` → strictly increasing. Do the finiteness check
   **after** `make_increasing` too. `make_increasing([f64::MAX, f64::MAX, 1.0])` gives
   `[MAX, inf, inf]` (verified), which `smooth` would return as `Ok`. That is contrived, but the check
   costs nothing once it sits after the repair.
3. **The weight contract is undefined at the one place every method shares** (`src/lib.rs:107`).
   NaN and inf weights are refused, but zero and negative weights are accepted (verified:
   `smooth(MovingLine, …, &[0.0; 200])` and `&[-1.0; 200]` both return `Ok`). Task 8 computes
   `R = σ²/w`, which is ∞ at 0 and a negative variance below 0. Task 5's Whittaker system is singular
   when all weights are 0 (the second-difference penalty has lines in its null space) and indefinite
   for negative weights. Decide this once, here: refuse `w < 0` (a new `SmoothError::BadWeight`, or
   reuse `NotFinite` with a broader message) and either refuse all-zero weights or clamp each weight
   to `[1e-3, 1]`. Add the cases to `bad_input_is_refused_by_every_method`. Task 12 only ever passes
   0.1 and 1.0, so this costs nothing.
4. **The 40k timing test sits close to its limit in the gate's profile** (`tests/suite.rs:143-159`).
   `mise run rs-check` runs `cargo test --workspace` in **debug**. There, Moving line alone takes
   **0.58 s** of its 1.0 s budget on this machine, while the whole workspace's tests run in parallel.
   On CI or a slower laptop that will flake, and Tasks 6/7 add heavier calibrations to the same test.
   Either gate the assertion on `#[cfg(not(debug_assertions))]` (the repo already does this in
   `adapters/engine/tests/clap_effect.rs:183`, and `rs-release-tests` exists for this), or make
   `moving_line::fit` O(n) per window with sliding sums as the brief allows. The centre-relative
   precision can be kept by re-basing per block. The test itself is meaningful: it runs the real
   calibration at 3 h / 40k beats.

### Minor

5. **Pending methods silently return the identity** (`src/lib.rs:81-87`). Inside the suite this is
   safe: moving a method into `CASES` without replacing its arm fails the drift test (EveryBeat's
   error is 32 ms against limits of 10–12 ms). The reverse slip is not caught: a task that replaces
   the arm but forgets to move the method out of `PENDING` leaves it untested. Add a check that every
   `PENDING` method still equals the input on `drift(1)`. Outside the suite, Task 12 runs in parallel
   with Task 8 (README round 5), so `smooth(Kalman)` can be a silent identity in between. A
   `Pending` smoother that returns `Failed("not implemented yet")` would surface through Task 12's
   `SmoothingFailed` note and still pass every current test, because the input checks come first.
6. **Lines later tasks will conflict on** (they are in hot spot **B**, and the README already warns):
   `src/lib.rs:5-7` (each task adds `mod x;`. Spline and whittaker both go after `moving_line`, so 4∥5
   conflict), `src/lib.rs:81-87` (every task deletes its `| Method::X` line from the shared or-pattern
   and rewrites the comment on line 81), and `tests/suite.rs:11-21` (`CASES`/`PENDING`). Task 5 also
   rewrites the slip test (`tests/suite.rs:49-65`) to pass 0.1 weights, and Task 8 deletes `PENDING`.
   All of these are trivial to resolve. One arm per pending method with its own `// Task N` comment
   would make each resolution "keep both lines".
7. **`make_increasing`'s doc claims more than the code does** (`src/calibrate.rs:45-47`). Values that
   are already increasing but less than 1 µs apart are left alone (verified: `[0, 1e-9, 2e-9]`
   unchanged), so "each value at least 1 µs after the one before" is false. It only enforces strict
   increase, which is what `smooth` needs. Fix the doc (the brief has the same wording). The repair
   lifts a dip to a 1 µs-spaced plateau, which downstream reads as an extreme local rate. That is
   acceptable as a last resort and becomes visible once finding 1 is in place.
8. **The test noise generator mixes poorly** (`tests/common/mod.rs:189-199`, the brief's code).
   Seeds that differ only in bit 4 or higher give almost the same noise: `gauss(1, i)` and
   `gauss(17, i)` differ by at most 0.0012σ over 200 beats, while seeds 1 and 3 differ by 2.2σ. The
   suite's seeds 1–4 happen to be independent. Later tasks that pick other seeds could believe they
   test fresh data when they do not. A splitmix64 step on `seed` before the xorshift fixes it, but it
   also changes every seed-tuned limit, so do it now or never.
9. **The suite's limits are tuned to the seed.** Moving line passes 0.012 on `drift(1)` with 0.0093,
   but across seeds 1–29 its error reaches 0.0122 (seeds 7 and 23). That is deterministic and
   therefore not flaky, but the margin is luck. Note it in the `CASES` doc comment so Tasks 4–8 set
   their limits with a margin (e.g. the worst of a few seeds).
10. **The calibration behaves as the spec says, which is worth stating in a doc.** RMS residual = σ
    means a σ above the true jitter oversmooths: on `drift(1)`, σ = 30 ms gives a 34 ms error, worse
    than Every beat's 32 ms. A σ below it undersmooths: σ = 5 ms gives 19 ms. This follows from L4,
    not from a bug. A one-line note on `best_odd_window`/`MovingLine` saves the next reader the
    surprise. On a noise-free line every window ties, and the smallest (3) is chosen, which is correct.
11. **The xtask test does not pin the deliberate exclusion** (`xtask/src/arch.rs:487-507`). It never
    asserts `!Layer::Adapter.may_depend_on(Layer::Smoothing)`, and line 494
    (`Adapter.may_depend_on(Application)`) tests nothing about smoothing. Swap that line for the
    negative assertion. `knows_no_plugin_format` and the plugin-format test include `Smoothing`, which
    is good. `App` (desktop) may depend on it through `target != Tool`, as on every layer.
    **Excluding adapters is right:** of Tasks 12–19, only Task 12 (`application`, `WarpPlan`) uses
    `infamous-beat-smoothing`. Tasks 13–19 reach smoothing through `domain::SmoothingMethod` and
    `application`. No adapter and no desktop crate needs a direct dependency. `mir` is allowed by the
    shared constraints, but no task uses it.
12. **Moving line ignores weights** (`src/moving_line.rs:148`). This is allowed ("methods without
    weights ignore them"), and the method is marked non-robust. A weighted line would be a two-line
    change (`w_j` in the four sums) and would let Task 12's 0.1 suspect weights help this method too.
    That is optional, outside this task's scope.
13. Cargo, deny and style are fine. `thiserror` and `serde_json` are both workspace dependencies,
    the lock file adds only the new package, the crate is in `members` and `default-members`, and the
    `[workspace.dependencies]` entry is alphabetical. Doc and comment density match `units`.
    `every_beat.rs:26` uses `unwrap_or_default()` to dodge `unwrap_used` in a unit test, which hides
    an `Err` as an empty vector. The assertion would still fail, so this is harmless, but an
    `#[allow]` like the suite's is more honest.

## Error-handling sweep (no panics found)

Empty, 1–3 beats → `TooFewBeats`. Weight count mismatch → `LengthMismatch` (checked before
finiteness, as the brief orders). NaN or inf in times, weights or σ → `NotFinite`. Duplicates and
unsorted times → `NotIncreasing`. σ ≤ 0 or 1e-300 → clamped to 1 µs. σ = 1e9 → the widest window.
Times at 1e5 s and 1e12 s → finite and strictly increasing. Moving line with n = 4 and w = 65 → exact.
`bisect` with lo = 0 or a NaN `f` → finite. `best_odd_window` with max < 3 or a NaN σ → 3. Moving
line's `denom` is always > 0 for m ≥ 2, and the `else 0.0` branch cannot be reached for n ≥ 4.
Centre-relative sums leave no cancellation at 3 h / 1e12 offsets.

# Task 6 review — sub-project 6b (live warp): `beat-smoothing` LOWESS

Commit reviewed: `a4379eb` on `feat/live-warp-task-06` (diff 9a0a818..a4379eb), worktree `lw-06`.
Reviewer: opus (spec compliance and quality). All experiments ran in a scratch clone, not in the worktree.

**Spec compliance: ✅** (with a doc gap, see M4). **Quality: not approved.** One Critical (C1) and two
Important findings (I1, I2).

## Verification done

- `cargo test --release -p infamous-beat-smoothing`: 23 unit + 11 suite tests pass. `cargo clippy --all-targets -D warnings`
  passes, and so does `cargo fmt --check`.
- **Is it Cleveland's algorithm?** I wrote an independent Python reference and ran it against the Rust code (through a dump
  harness on `robust_fit`) and against statsmodels 0.14 `lowess`. I used 60 random series, n ∈ {51…1001}, odd windows,
  half of them with ±0.05–0.3 outliers.
  - Rust with Cleveland's bandwidth (`reach` without the `+1`), compared with statsmodels: **≤ 1.1e-14** without delta, for
    it = 0 and it = 2, with and without outliers. One exception is window 5 with outliers (0.12). There statsmodels needs at
    least 2 non-zero weights and otherwise returns `y[i]`, which is the outlier itself. Rust falls back to the caller's weights
    instead, which is the better choice.
  - With delta: the bodies agree to 3e-5 and the last stride to 5e-4. That gap is entirely statsmodels' end quirk: when the rest
    of the series is within delta, `update_indices` fits n−2 and then n−1. When I model that quirk in the reference, it matches
    statsmodels to 1e-14. R's `clowess` fits n directly, as the Rust code does. The Rust code matches my reference to **≤ 2e-15**,
    with delta and with robustness.
  - As built (`reach = farthest + 1`), the interior is **identical to Cleveland with k + 2 beats** (1.7e-16). The edges differ by
    up to 5.6e-3. Against statsmodels at the same k, the difference is up to 0.013 s.
- The detrend changes nothing mathematically. A local linear fit is affine-equivariant, and the residuals, and so the
  robustness weights, are unchanged. Precision at 1e5 s: |out(y + 1e5) − 1e5 − out(y)| ≤ 1.9e-11 (without the detrend it
  is 2e-10, so it is cosmetic at real magnitudes). At 1e7 s it is 2.2e-9.
- The suite numbers reproduce exactly (seeds 1..=40): interior 0.0160, full 0.0198, mean RMS 0.0060, slip neighbours 0.0126.
- Delta (window/10): on calibrated output, nodes against an exact fit at every beat differ by ≤ 9e-4 (drift, 40k beats, ritardando),
  and the accuracy is the same (RMS 0.0076 against 0.0077). With a fixed wide window the error is larger: w = 199 on 200 beats
  gives 0.022, and the ritardando at w = 81 gives 0.078. The calibration never picks windows like that on sane input.
- Monotonicity of the kept RMS in the window: 63 small drops in 1970 steps, mostly an even/odd alternation (the even windows
  are asymmetric). Near σ there is one seed with 3 adjacent crossings, so it does no harm on the drift data. But see C1.
- Route decision: `lowess` 5.0.0 is MIT OR Apache-2.0, about **11.3k lines** with 5 dependencies, and its public API has no
  per-point prior weights (`run_with_weights` is `pub(crate)`, used for CV). The brief requires that "either way the caller's
  weights multiply the robustness weights", so the crate cannot meet the brief as it stands. Writing it is **sound**.
- Merge check (scratch clone): 6 + 5, 6 + 4 and 6 + 8 merge cleanly; **6 + 7 conflicts** in `tests/suite.rs` (I1).

## Findings

### Critical

**C1. The calibration runs away on any tempo change. LOWESS then misses the beats by seconds.**
`crates/beat-smoothing/src/lowess.rs:47-52` together with `kept_rms` at `:108-120`.
The span is bisected until the RMS *over the beats with robustness weight ≥ 0.5* equals σ (the brief's rule).
When a window is too wide, its bias concentrates on the beats around the change. Those beats get robustness weight 0
and leave the RMS, so the kept RMS stays below σ while the fit gets worse, and the bisection keeps widening. Measured with
the Rust code on 200 beats (100 at 120 BPM, then the new tempo), 12 ms jitter, σ = 12 ms, 5 seeds:

| input | LOWESS worst error | Moving line worst error |
|---|---|---|
| step 120→110 | **0.959 s** | 0.052 s |
| step 120→100 | **2.21 s** | – |
| step 120→90 | **3.73 s** (window 65–137 of 201; 59 beats dropped from the RMS) | 0.098 s |
| 120→90 over 32 beats | 2.00 s | – |
| step 120→60 | 11.3 s | – |

That is several beats off, on a method that sits in the user's list. Tempo changes between sections, and a tracker's
octave flips, are ordinary input. The suite has no tempo-step case, so no method is checked for this.

The fix I tried (Python reference, which reproduces the Rust numbers exactly): calibrate on **all** beats with each squared
residual clipped at (3σ)². A slip then costs at most 3σ, but a systematic misfit counts in full.
- Step 120→110: 0.084 s; step 120→90: 0.31 s (the kink itself).
- Suite drift, seeds 1..=40: interior 0.0130, full 0.0150, mean RMS **0.0043** (as built: 0.0060).
- Slip neighbours: 0.0135 (limit 0.02).

The rule is the brief's, not a mistake by the implementer, so the orchestrator or the user has to decide. Add a tempo-step
case to the shared suite (all methods) whatever the decision. Also note that, as built, LOWESS has the worst mean RMS of all
the smoothers (Moving line 0.0049), a sign that the kept-RMS rule oversmooths in general: it picks windows of 35–44 where the
clipped rule picks 23–33.

### Important

**I1. The `CASES` slot edit conflicts with Task 7.** `crates/beat-smoothing/tests/suite.rs:58-68`.
Two things went wrong. The `// Task 6` line was kept instead of replaced, which is harmless. And the blank line between the
Task 6 and Task 7 slots is gone. rustfmt deletes a blank line between `},` and a comment inside an array literal, so the
frame's "keep the blank lines" cannot survive fmt once a slot holds an entry. That is a Task 3 frame flaw, and Task 7 and Task 8
hit it too (7 + 8 also conflict). Verified: 6 + 7 conflicts. Restoring the blank line alone gets undone by fmt. A layout that
is fmt-stable and merges cleanly with 4, 5, 7 and 8 (all verified):

```rust
    // Task 6 (Lowess): replace this line with its `Limits { .. }` entry.
    // The span is chosen …
    Limits { method: Method::Lowess, …, robust: true },
    // (end of Task 6)

    // Task 7 (SavitzkyGolay): …
```

A comment line before the blank keeps the blank. Otherwise the orchestrator resolves the trivial conflict at merge. Either
way, tell Tasks 7 and 8.

**I2. Neither the unit test nor the suite can tell robust LOWESS from plain LOWESS.**
The mutant `ROBUST_ITERATIONS = 0` **survives** the whole suite.
- `a_single_outlier_is_ignored_without_being_told` (`lowess.rs:231-241`): without robustness, z[29] and z[31] are off by
  0.0054, within the 0.01 tolerance (as built: 0.0000). The tolerance comes from the brief, but this test is the only one
  meant to pin "ignores slips without being told". Tighten it to 1e-3 and also assert `|z[30] − 15| < 1e-3` (as built 0.0000,
  without robustness 0.0056).
- Suite `robust_methods_are_not_bent_by_a_slip`: without robustness the slip neighbours are off by **0.0078**, better than the
  robust 0.0126. The kept-RMS calibration already drops the slips and widens the window, which dilutes them. So `robust: true`
  passes for a method that is not robust. After Task 5 merges, the suite gives the slipped beats weight 0.1, which weakens the
  test further.

### Minor

**M1. Mutants that survive and are not equivalent.** I ran 23 mutants: 12 killed, 11 survived.
- Bisquare not squared (`(1 − u²)` instead of `(1 − u²)²`).
- The right edge shrinks the window instead of shifting it (`lo` without `.min(n − window)`), so edge handling is not pinned.
- No fallback when every robustness weight is 0 (`lowess.rs:210-213`): never reached.
- Lower bound 1 beat instead of 4 (`:47`), and window minimum 2 instead of 4 (`window_of`): never reached, because the suite
  calibrates to about 40 beats.
- A 4-step search instead of 24: the calibration is coarse but passes.

Survivors that are equivalent or close to it: no robustness (I2), no detrend, window = 2× span (the calibration absorbs it),
and Cleveland's `reach` without the `+1`.

Killed: tricube → uniform, stride = window, stride 1 (the 40k timing test), interpolation holding the previous node, ignoring
the caller's weights, MAD cutoff 2 or 60, scale = max |r|, scale = first quartile, no scale floor, local constant instead of a
line, and calibrating on all beats (KEPT = 0).

Worth adding: a short-window edge test, and a test where only one neighbour keeps a robustness weight.

**M2. The `+1` in `reach` (`lowess.rs:193`) is not Cleveland's bandwidth.** It equals Cleveland with k + 2 in the interior
(1.7e-16) but differs at the edges. The comment explains the intent. The module doc ("LOWESS (Cleveland 1979)", "Cleveland's
`delta`") should say that the bandwidth is the farthest neighbour + 1 beat and that delta is window/10, not Cleveland's 1 % of
the range. Neither is wrong, but anyone comparing with R or statsmodels will otherwise be confused.

**M3. The median is the upper median for even n** (`bisquare`, `lowess.rs:151-156`). R and statsmodels average the two middle
values. The scale is slightly larger. It does no harm, but document it or average.

**M4. The docs still name the crate.** Spec L4 (`2026-10-21-live-warp-design.md:35`), §1 (`:49` "deps `splinefit`, `lowess`"),
the §4 table (`:114` "`lowess` crate") and plan README:16 all say the `lowess` crate. The task file records the decision; the
spec does not. The orchestrator should update the spec at merge.

**M5. The module doc and task text get facts about the crate wrong.** `lowess.rs:7` says its "panics on short input are not under
our control", but 5.0.0 validates its input and returns `LowessError` from `fit`. The task file (`task-06-lowess.md:13`) says
"~2k-line"; it is about 11.3k lines with 5 dependencies. The decision stands on the missing prior weights alone. State that and
drop the guesses.

**M6. Too few beats or mismatched weights return the input unchanged** (`lowess.rs:42-44`). Through `smooth` the frame refuses
these cases first, so the branch cannot be reached. Through the public `smoother(Method::Lowess).smooth(..)` it silently
returns `Ok` with unsmoothed or mis-weighted times, and nothing documents that. Return `Err(SmoothError::TooFewBeats(n))` /
`LengthMismatch`, as the frame does, or at least document it. Moving line has no such guard, so the methods differ here
anyway.

**M7. `kept_rms` ignores the caller's weights.** A beat the caller marks as doubtful (0.1) still counts fully in the calibration
RMS unless the robustness weights drop it. Whittaker–Eilers uses a weighted residual. Consider `w·r²`, or say why not.

**M8. The `Cargo.toml` slot line (`Cargo.toml:15`) is still there.** "replace this line with `lowess.workspace = true` (if the crate
is used)" no longer applies. Leave it (merge-safe) or turn it into "Task 6: no crate". Cosmetic.

**M9. The limits.** Interior 0.024 against 0.0160 measured (+50 %), full 0.03 against 0.0198 (+52 %), mean RMS 0.0075 against
0.0060 (+25 %). The suite checks seeds 1..=10, but the limits were measured on 1..=40, so the margins are real and in line with
Moving line's (+22 %). Not too loose for a guard against blow-ups. If C1's fix is taken, all of them should be re-measured and
tightened (mean RMS would be about 0.0043).

**M10. Small style points.** The search runs 24 bisect steps plus 1 final fit, each fit being 3 passes. For n = 200 about 8 steps
reach every window, but the cost is negligible (40k beats: 0.13 s). The 1e-3 tolerance in `the_nodes_do_not_change_the_curve_much`
is loose, yet it still kills the stride = window mutant. Otherwise the code reads well: small functions, named constants with
reasons, no panics reachable through `smooth` (n ≥ 4 is guaranteed), and finite output on the suite's extreme σ and 1e12 offsets.

## Task-file edits
These are fine and clearly marked: the decision note, the as-built section, and the brief's `vec!` → array and gate notes.
Fix the "~2k-line" figure (M5).

## Verdict
The hand-written route is justified, and the code is a faithful Cleveland LOWESS: exact against statsmodels and R where the
algorithms coincide, with every difference explained. Blocking: C1, a design-level calibration failure on tempo changes,
which needs a decision. Also I1 (the merge conflict) and I2 (the tests cannot see robustness at all).
